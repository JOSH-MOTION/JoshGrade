import { useEffect, useRef, useState } from "react";
import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import { revealItemInDir } from "@tauri-apps/plugin-opener";

export type Job = {
  id: number; kind: string; title: string; progress: number;
  state: "running" | "done" | "failed" | "cancelled"; message?: string | null; outputs: string[]; started: number; again?: boolean;
};

const baseName = (p: string) => p.split(/[\\/]/).pop() ?? p;
const reveal = /Mac/.test(navigator.platform || navigator.userAgent) ? "Show in Finder" : "Show in folder";
/** Never says 100% before the file is finished. */
const percent = (p: number) => Math.min(99, Math.max(0, Math.floor(p * 100)));

/** How long a job still takes, from how fast it went in the last minute or so. */
function left(seen: [number, number][]): string | null {
  const [t1, p1] = seen[seen.length - 1] ?? [0, 0];
  const first = seen.find((s) => t1 - s[0] < 75000);
  if (!first || t1 - first[0] < 8000 || p1 - first[1] < 0.002) return null;
  const s = ((1 - p1) * (t1 - first[0])) / (p1 - first[1]) / 1000;
  if (s < 50) return "less than a minute left";
  const m = Math.round(s / 60);
  return m < 60 ? `about ${Math.max(1, m)} min left` : `about ${Math.floor(m / 60)} h ${Math.round((m % 60) / 5) * 5} min left`;
}

/** Background jobs: a button in the corner that opens the list of exports running and done. */
export function JobsTray() {
  const [jobs, setJobs] = useState<Record<number, Job>>({});
  const [open, setOpen] = useState(false);
  const [flash, setFlash] = useState(false);
  const seen = useRef<Record<number, [number, number][]>>({});

  useEffect(() => {
    invoke<Job[]>("jobs_list").then((l) => setJobs(Object.fromEntries((l ?? []).map((j) => [j.id, j])))).catch(() => {});
    const un = listen<Job>("job", (e) => {
      const j = e.payload;
      const s = (seen.current[j.id] ??= []);
      if (j.progress >= 0) {
        // started again on the processor: what was measured before says nothing now
        if (s.length && j.progress < s[s.length - 1][1] - 0.02) s.length = 0;
        if (!s.length || performance.now() - s[s.length - 1][0] > 900) s.push([performance.now(), j.progress]);
        if (s.length > 120) s.splice(0, s.length - 120);
      }
      setJobs((m) => {
        const prev = m[j.id];
        if (!prev) setOpen(true); // show the tray when a new job starts
        if (prev?.state === "running" && j.state !== "running") {
          setFlash(true);
          setTimeout(() => setFlash(false), 1600);
        }
        return { ...m, [j.id]: j };
      });
    });
    return () => void un.then((f) => f());
  }, []);

  const list = Object.values(jobs).sort((a, b) => b.id - a.id);
  if (!list.length) return null;
  const running = list.filter((j) => j.state === "running");
  const all = running.length ? percent(running.reduce((a, j) => a + Math.max(0, j.progress), 0) / running.length) : 0;
  const clear = async () => {
    await invoke("jobs_clear");
    setJobs((m) => Object.fromEntries(Object.entries(m).filter(([, j]) => j.state === "running")));
  };

  return (
    <div className={`jobs ${open ? "open" : ""}`}>
      {open && (
        <div className="jobs-panel" role="dialog" aria-label="Background jobs">
          <div className="jobs-head">
            <strong>Jobs</strong>
            <span className="muted">{running.length ? `${running.length} running` : "All done"}</span>
            {list.some((j) => j.state !== "running") && <button className="link" onClick={clear}>Clear finished</button>}
            <button className="link" onClick={() => setOpen(false)} aria-label="Hide jobs">Hide</button>
          </div>
          <ul>
            {list.map((j) => {
              const more = [left(seen.current[j.id] ?? []), j.message].filter(Boolean).join(". ");
              return (
                <li key={j.id} className={`job ${j.state}`}>
                  <div className="job-top">
                    <span className="job-title" title={j.title}>{j.title}</span>
                    {j.state === "running" ? (
                      <button className="link" onClick={() => invoke("job_cancel", { id: j.id })}>Stop</button>
                    ) : j.state === "done" && j.outputs[0] ? (
                      <button className="link" onClick={() => revealItemInDir(j.outputs[0])}>{reveal}</button>
                    ) : j.state === "failed" && j.again ? (
                      <button className="link" onClick={() => invoke("job_again", { id: j.id }).then(() => setJobs((m) => Object.fromEntries(Object.entries(m).filter(([k]) => +k !== j.id)))).catch(() => {})}>Try again</button>
                    ) : null}
                  </div>
                  {j.state === "running" && (
                    <div className="job-now">
                      <div className={`job-bar ${j.progress < 0 ? "indeterminate" : ""}`} role="progressbar" aria-label={j.title} aria-valuemin={0} aria-valuemax={100} aria-valuenow={j.progress < 0 ? undefined : percent(j.progress)}>
                        <span style={{ width: j.progress < 0 ? undefined : `${j.progress * 100}%` }} />
                      </div>
                      <strong>{j.progress < 0 ? "" : `${percent(j.progress)}%`}</strong>
                    </div>
                  )}
                  <div className="job-msg">
                    {j.state === "running" && (more ? more[0].toUpperCase() + more.slice(1) : "Working…")}
                    {j.state === "done" && (j.outputs.length > 1 ? `Saved ${j.outputs.length} files` : j.outputs[0] ? `Saved ${baseName(j.outputs[0])}` : "Done")}
                    {j.state === "failed" && <span className="err">{j.message}</span>}
                    {j.state === "cancelled" && "Stopped"}
                  </div>
                </li>
              );
            })}
          </ul>
        </div>
      )}
      <button className={`jobs-btn ${flash ? "flash" : ""}`} onClick={() => setOpen((o) => !o)} aria-expanded={open}>
        {running.length ? <span className="jobs-ring" style={{ background: `conic-gradient(var(--accent) ${all}%, rgba(255,255,255,.18) 0)` }} aria-hidden /> : <span className="jobs-dot" aria-hidden />}
        {running.length ? `${running.length > 1 ? `${running.length} jobs` : "Exporting"} ${all}%` : "Jobs"}
      </button>
    </div>
  );
}
