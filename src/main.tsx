import React, { useEffect, useState } from "react";
import ReactDOM from "react-dom/client";
import App from "./App";
import VideoApp from "./VideoApp";
import { JobsTray } from "./Jobs";
import { openWork, saveNow, saved, useKept } from "./work";
import "./styles.css";
import "./video.css";

type Mode = "photo" | "video";

function Root() {
  const [mode, setMode] = useState<Mode>(() => saved<{ mode: Mode }>("place")?.mode ?? "photo");
  useKept("place", { mode }, [mode]);
  // Cmd/Ctrl+S: everything is saved by itself anyway, but this does it now and says so
  const [note, setNote] = useState<string | null>(null);
  useEffect(() => {
    let t: ReturnType<typeof setTimeout>;
    const k = async (e: KeyboardEvent) => {
      if (!(e.metaKey || e.ctrlKey) || e.altKey || e.shiftKey || e.key.toLowerCase() !== "s") return;
      e.preventDefault();
      e.stopPropagation();
      if (e.repeat) return;
      const why = await saveNow();
      setNote(why ? `Couldn't save: ${why}` : "Saved");
      clearTimeout(t);
      t = setTimeout(() => setNote(null), why ? 8000 : 1600);
    };
    window.addEventListener("keydown", k, true);
    return () => window.removeEventListener("keydown", k, true);
  }, []);
  const sw = (
    <div className="mode-switch seg" role="tablist" aria-label="Workspace">
      <button role="tab" aria-selected={mode === "photo"} className={mode === "photo" ? "on" : ""} onClick={() => setMode("photo")}>Photos</button>
      <button role="tab" aria-selected={mode === "video"} className={mode === "video" ? "on" : ""} onClick={() => setMode("video")}>Video</button>
    </div>
  );
  // Both stay mounted so switching never loses your work.
  return (
    <>
      <App modeSwitch={sw} active={mode === "photo"} />
      <VideoApp modeSwitch={sw} active={mode === "video"} />
      <JobsTray />
      {note && <div className={`saved-note ${note === "Saved" ? "" : "bad"}`} role="status">{note}</div>}
    </>
  );
}

// Windows / Linux draw their own title bar, so there are no Mac window buttons to leave room for
if (!/Mac/.test(navigator.platform || navigator.userAgent)) document.documentElement.classList.add("not-mac");

openWork().then(() =>
  ReactDOM.createRoot(document.getElementById("root")!).render(
    <React.StrictMode>
      <Root />
    </React.StrictMode>,
  ),
);
