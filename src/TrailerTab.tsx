import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import { convertFileSrc, invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import { open } from "@tauri-apps/plugin-dialog";
import { Template, TemplateTile } from "./CaptionTemplates";
import type { EditItem } from "./EditTab";
import { KBlock, KineticView } from "./Kinetic";
import { FitFrame, PreviewNote, usePlayer, usePreviewSource } from "./preview";
import { PlaceLayer, point } from "./Place";
import { Lower, LowerList, LowerView, plainLower } from "./Lowers";

type Word = { text: string; start: number; end: number; prob: number };
type Transcript = { language: string; duration: number; words: Word[] };
type Line = { id: number; path: string; start: number; end: number; text: string; words: Word[]; why?: string[]; focus?: number | null; position?: string | null };
type Pick = { start: number; end: number; text: string; words: Word[]; score: number; why: string[] };
type Look = { id: string; name: string; description: string };
type Overlay = { path: string; start: number; blend: "alpha" | "screen" };
type ModelState = { id: string; label: string; size_mb: number; description: string; downloaded: boolean };

const baseName = (p: string) => p.split(/[\\/]/).pop() ?? p;
const dirName = (p: string) => p.slice(0, Math.max(p.lastIndexOf("/"), p.lastIndexOf("\\")));
const stem = (p: string) => baseName(p).replace(/\.[^.]+$/, "");
const fmt = (t: number) => {
  const h = Math.floor(t / 3600);
  const m = Math.floor((t % 3600) / 60);
  const s = (t % 60).toFixed(1).padStart(4, "0");
  return h ? `${h}:${String(m).padStart(2, "0")}:${s}` : `${m}:${s}`;
};
// must match trailer.rs, so the preview cuts where the export cuts
const LEAD = 0.12;
const TAIL = 0.4;
const MEDIA = ["mov", "webm", "mp4", "mkv", "png", "webp", "jpg", "jpeg"];
const KEY = "joshgrade-trailer";

type Saved = { lines: Line[]; opts: Opts };
type Opts = {
  style: string; scale: number; position: string; tall: boolean; title: string; subtitle: string; voice: boolean; music: string | null; level: number;
  darken: number; bars: boolean; grade: boolean; look: string; strength: number; auto: boolean; overlays: Overlay[]; wide: boolean; alsoTall: boolean; seconds: number; lowers: Lower[];
};
const FRESH: Opts = {
  style: "sermon-impact", scale: 1, position: "lower", tall: false, title: "", subtitle: "", voice: true, music: null, level: 0.5,
  darken: 0.3, bars: false, grade: false, look: "natural", strength: 1, auto: true, overlays: [], wide: true, alsoTall: true, seconds: 45, lowers: [],
};
function load(): Saved {
  try {
    const s = JSON.parse(localStorage.getItem(KEY) ?? "null");
    if (s && Array.isArray(s.lines)) return { lines: s.lines, opts: { ...FRESH, ...s.opts } };
  } catch {
    /* start fresh */
  }
  return { lines: [], opts: FRESH };
}

export function TrailerTab({ items, setItems, templates, models, transcribe, transcripts, run, needEngine, toast, addVideos, visible }: {
  items: EditItem[];
  setItems: (f: (p: EditItem[]) => EditItem[]) => void;
  templates: Template[];
  models: ModelState[];
  transcripts: Record<string, Transcript>;
  transcribe: (path: string, language: string) => Promise<Transcript | null>;
  run: { percent: number; latest: string } | null;
  /** What to show when no caption engine is downloaded yet. */
  needEngine: React.ReactNode;
  toast: (t: string) => void;
  addVideos: () => void;
  visible: boolean;
}) {
  const first = useRef(load());
  const [lines, setLines] = useState<Line[]>(first.current.lines);
  const [o, setO] = useState<Opts>(first.current.opts);
  const set = <K extends keyof Opts>(k: K, v: Opts[K]) => setO((p) => ({ ...p, [k]: v }));
  const [sel, setSel] = useState(0); // chosen video
  const [cur, setCur] = useState<number | null>(null); // line being played, by id
  const [all, setAll] = useState(false); // playing the whole trailer
  const [now, setNow] = useState(0);
  const [inPt, setIn] = useState<number | null>(null);
  const [language, setLanguage] = useState("en");
  const [busy, setBusy] = useState<string | null>(null);
  const [looks, setLooks] = useState<Look[]>([]);
  const [blocks, setBlocks] = useState<{ tall: boolean; of: Record<number, KBlock[]> }>({ tall: false, of: {} });
  const [onlyThis, setOnlyThis] = useState(false); // moving the words moves one line, not all
  const [draft, setDraft] = useState<{ p: number; url: string | null } | null>(null);
  const vref = useRef<HTMLVideoElement>(null);
  const nextId = useRef(Math.max(0, ...first.current.lines.map((l) => l.id)) + 1);

  useEffect(() => {
    try {
      localStorage.setItem(KEY, JSON.stringify({ lines, opts: o }));
    } catch {
      /* not saved this time */
    }
  }, [lines, o]);
  useEffect(() => {
    invoke<Look[]>("list_looks").then((l) => setLooks(l ?? [])).catch(() => {});
    const un = listen<number>("draft-progress", (e) => setDraft((d) => d && !d.url ? { ...d, p: e.payload } : d));
    return () => void un.then((f) => f());
  }, []);
  // videos a saved trailer was made from come back with it
  useEffect(() => {
    const missing = [...new Set(first.current.lines.map((l) => l.path))];
    if (!missing.length) return;
    invoke<{ items: (EditItem & { error?: string | null })[] }>("media_collect", { paths: missing })
      .then((r) => {
        const good = (r?.items ?? []).filter((i) => !i.error && i.info);
        setItems((p) => [...p, ...good.filter((g) => !p.some((x) => x.path === g.path))]);
        const have = new Set(good.map((g) => g.path));
        const lost = missing.filter((m) => !have.has(m));
        if (lost.length) toast(`Your last trailer used ${baseName(lost[0])}, which isn't there any more. Plug in its drive or remove those lines.`);
      })
      .catch(() => {});
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, []);

  const line = lines.find((l) => l.id === cur);
  const path = line?.path ?? items[sel]?.path;
  const source = usePreviewSource(path, visible);
  usePlayer(vref, path, source.url, visible, !!draft?.url);
  const [W, H] = o.tall ? [1080, 1920] : [1920, 1080];

  // where the words go, from the engine that burns them in
  const layKey = JSON.stringify([lines.map((l) => [l.id, l.start, l.end, l.text, l.position]), o.style, o.scale, o.position, o.tall]);
  useEffect(() => {
    const t = setTimeout(async () => {
      const out: Record<number, KBlock[]> = {};
      for (const l of lines) {
        if (!l.text.trim()) continue;
        out[l.id] = (await invoke<KBlock[]>("kinetic_layout", { cues: [{ start: l.start, end: l.end + TAIL - 0.08, text: l.text, words: l.words }], design: o.style, width: W, height: H, scale: o.scale, position: l.position ?? o.position }).catch(() => [])) ?? [];
      }
      setBlocks({ tall: W < H, of: out });
    }, 120);
    return () => clearTimeout(t);
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [layKey]);

  // speaker position for the tall crop
  useEffect(() => {
    if (!o.tall) return;
    const need = lines.filter((l) => l.focus === undefined);
    if (!need.length) return;
    invoke<(number | null)[]>("trailer_focus", { lines: need.map(plain) })
      .then((f) => setLines((ls) => ls.map((l) => { const i = need.findIndex((n) => n.id === l.id); return i < 0 ? l : { ...l, focus: f?.[i] ?? null }; })))
      .catch(() => {});
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [o.tall, lines.map((l) => `${l.id}${l.focus === undefined}`).join()]);

  // ---------- playing: smooth clock, and hop from line to line
  const goto = useCallback((l: Line) => {
    const v = vref.current;
    if (!v) return;
    v.currentTime = Math.max(0, l.start - LEAD);
    v.play().catch(() => {});
  }, []);
  const loaded = useRef<string>("");
  useEffect(() => {
    const v = vref.current;
    if (!visible) {
      setCur(null);
      setAll(false);
      setDraft(null);
      loaded.current = "";
      return;
    }
    if (line && v && loaded.current === source.url) goto(line);
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [cur, visible]);
  useEffect(() => {
    let raf = 0;
    let drawn = 0;
    const tick = (at: number) => {
      const v = vref.current;
      if (v) {
        // the words need a smooth clock; the full video only a rough one
        if (at - drawn > (line ? 30 : 240)) {
          drawn = at;
          setNow(v.currentTime);
        }
        if (line && !v.paused && !v.seeking && v.currentTime >= line.end + TAIL) {
          const i = lines.findIndex((l) => l.id === line.id);
          const n = all ? lines[i + 1] : undefined;
          if (n) setCur(n.id);
          else {
            v.pause();
            setAll(false);
          }
        }
      }
      raf = requestAnimationFrame(tick);
    };
    if (visible) raf = requestAnimationFrame(tick);
    return () => cancelAnimationFrame(raf);
  }, [line, lines, all, visible]);
  const play = (id: number, whole: boolean) => {
    setDraft(null);
    setAll(whole);
    if (id === cur && line) goto(line);
    else setCur(id);
  };

  // ---------- lines
  const edit = (id: number, f: (l: Line) => Partial<Line>) => setLines((ls) => ls.map((l) => (l.id === id ? { ...l, ...f(l) } : l)));
  const nudge = (id: number, k: "start" | "end", d: number) =>
    edit(id, (l) => {
      const v = Math.max(0, +(l[k] + d).toFixed(2));
      return k === "start" ? (v < l.end - 0.3 ? { start: v, focus: undefined } : {}) : v > l.start + 0.3 ? { end: v, focus: undefined } : {};
    });
  const move = (i: number, d: number) =>
    setLines((ls) => {
      const j = i + d;
      if (j < 0 || j >= ls.length) return ls;
      const n = [...ls];
      [n[i], n[j]] = [n[j], n[i]];
      return n;
    });
  const video = items[sel];

  const findLines = async () => {
    if (!video) return;
    try {
      let t: Transcript | null | undefined = transcripts[video.path];
      if (!t) {
        setBusy("Listening to the sermon…");
        t = await transcribe(video.path, language);
      }
      if (!t) return;
      if (!t.words.length) return toast("No speech was found. Mark the lines yourself with Mark start and Mark end.");
      setBusy("Choosing the strongest lines…");
      const picks = await invoke<Pick[]>("trailer_suggest", { path: video.path, words: t.words, seconds: o.seconds });
      if (!picks.length) return toast("No line stood out clearly. Mark the lines yourself with Mark start and Mark end.");
      const add = picks.map((p) => ({ id: nextId.current++, path: video.path, start: p.start, end: p.end, text: p.text, words: p.words, why: p.why }));
      // lines typed or picked from other videos stay
      setLines((ls) => [...ls.filter((l) => l.path !== video.path || !l.why), ...add]);
      setCur(null);
    } catch (e) {
      toast(`Couldn't finish: ${e}`);
    } finally {
      setBusy(null);
    }
  };

  const addMarked = () => {
    const v = vref.current;
    if (!v || !path || inPt === null || v.currentTime <= inPt + 0.3) return;
    const id = nextId.current++;
    const [a, b] = [inPt, v.currentTime];
    const words = (transcripts[path]?.words ?? []).filter((w) => w.start >= a - 0.15 && w.end <= b + 0.15);
    setLines((ls) => [...ls, { id, path, start: a, end: b, text: words.map((w) => w.text.trim()).join(" "), words }]);
    setIn(null);
    v.pause();
    setTimeout(() => document.getElementById(`tl-text-${id}`)?.focus(), 60);
  };

  const total = lines.reduce((a, l) => a + l.end - l.start + LEAD + TAIL, 0) + (o.title.trim() ? 3.5 : 0);
  // where each line starts in the finished trailer
  const starts = lines.map((_, i) => lines.slice(0, i).reduce((a, l) => a + l.end - l.start + LEAD + TAIL, 0));
  const at = line ? starts[lines.indexOf(line)] + Math.max(0, now - line.start + LEAD) : 0;
  const place = (p: string) => {
    if (onlyThis && line) return edit(line.id, () => ({ position: p }));
    set("position", p);
    setLines((ls) => ls.map((l) => (l.id === line?.id ? { ...l, position: null } : l)));
  };
  const spec = (tall: boolean) => ({
    lowers: o.lowers.filter((l) => l.name.trim()).map((l) => plainLower(l, l.at)),
    lines: lines.map(plain), style: o.style, scale: o.scale, position: o.position, tall, title: o.title, subtitle: o.subtitle,
    voice: o.voice, music: o.music, music_level: o.level, overlays: o.overlays, darken: o.darken, bars: o.bars, draft: false,
  });
  const grade = o.grade ? { auto: o.auto, look: o.look, strength: o.strength } : null;

  const makeDraft = async () => {
    vref.current?.pause();
    setDraft({ p: 0, url: null });
    try {
      const f = await invoke<string>("trailer_draft", { spec: spec(o.tall), grade });
      setDraft({ p: 1, url: convertFileSrc(f) });
    } catch (e) {
      setDraft(null);
      if (!/cancel/i.test(String(e))) toast(`Couldn't make the preview: ${e}`);
    }
  };
  const exportIt = async () => {
    const dir = await open({ directory: true, title: "Where should the trailer go?", defaultPath: dirName(lines[0].path) });
    if (typeof dir !== "string") return;
    try {
      await invoke("job_trailer", { spec: spec(false), grade, wide: o.wide, tall: o.alsoTall, outDir: dir, name: `${stem(lines[0].path)}_trailer` });
      toast("Making the trailer in the background. Follow it in Jobs (bottom left).");
    } catch (e) {
      toast(String(e));
    }
  };
  const pickFile = async (title: string, ext: string[]) => {
    const r = await open({ multiple: false, title, filters: [{ name: title, extensions: [...ext, ...ext.map((e) => e.toUpperCase())] }] });
    return typeof r === "string" ? r : null;
  };

  const designs = useMemo(() => templates.filter((t) => t.mode === "kinetic"), [templates]);
  const engine = models.some((m) => m.downloaded);
  const shown = line && blocks.tall === o.tall ? blocks.of[line.id] ?? [] : [];

  return (
    <>
      <aside className="strip media-lists" aria-label="Videos for the trailer">
        <section>
          <h2>Videos</h2>
          {items.length ? (
            <ul className="media-list">
              {items.map((c, i) => (
                <li key={c.path} className={i === sel ? "on" : ""} title={c.path} onClick={() => { setSel(i); setCur(null); setAll(false); setDraft(null); }}>
                  <span className="mi-icon video" aria-hidden>▶</span>
                  <span className="mi-name">{baseName(c.path)}</span>
                  <span className="mi-dur">{c.info ? fmt(c.info.duration).replace(/\.\d$/, "") : ""}</span>
                  <button className="mi-remove" aria-label={`Remove ${baseName(c.path)}`} onClick={(e) => { e.stopPropagation(); setItems((p) => p.filter((x) => x.path !== c.path)); setLines((ls) => ls.filter((l) => l.path !== c.path)); setSel(0); setCur(null); }}>×</button>
                </li>
              ))}
            </ul>
          ) : (
            <p className="hint-small">Add the sermon video. You can add more than one.</p>
          )}
        </section>
      </aside>

      <main className="stage trailer-stage">
        {!items.length ? (
          <div className="empty">
            <div className="empty-frame">
              <h1>Make a sermon trailer</h1>
              <p>JoshGrade listens to the preaching, finds the strongest lines and puts them on screen as big cinematic words. You choose which lines stay, change the words, then add music and colour.</p>
              <div className="empty-actions"><button className="primary" onClick={addVideos}>Add videos</button></div>
              <p className="formats">Preaching in Twi, or mixing Twi and English? Mark the lines yourself and type the words.</p>
            </div>
          </div>
        ) : (
          <>
            <div className="tr-player">
              <FitFrame className={`tr-frame ${o.tall ? "tall" : ""}`} ratio={W / H}>
                {draft?.url ? (
                  <video key={draft.url} src={draft.url} controls autoPlay />
                ) : (
                  <>
                    <video
                      ref={vref}
                      preload="auto"
                      controls={!line}
                      onClick={() => line && (vref.current?.paused ? vref.current.play() : vref.current?.pause())}
                      style={{ objectPosition: `${(line?.focus ?? 0.5) * 100}% 50%`, filter: line && o.darken ? `brightness(${1 - o.darken * 0.9})` : undefined }}
                      onLoadedMetadata={() => { loaded.current = source.url; if (line) goto(line); }}
                      onError={() => !source.making && !source.light && toast("This player can't show the file directly. A light copy will be used if one can be made.")}
                    />
                    {line && o.lowers.map((l) => <LowerView key={l.id} l={l} t={at - l.at} w={W} h={H} />)}
                    {line && (
                      <PlaceLayer drawn={blocks} onPlace={place} onTap={() => (vref.current?.paused ? vref.current.play().catch(() => {}) : vref.current?.pause())}>
                        <KineticView blocks={shown} t={now} w={W} h={H} />
                      </PlaceLayer>
                    )}
                    {line && o.bars && !o.tall && <><span className="tr-bar top" /><span className="tr-bar bottom" /></>}
                  </>
                )}
                {draft && !draft.url && (
                  <div className="tr-veil" role="status">
                    <p>Making the preview… {Math.round(draft.p * 100)}%</p>
                    <div className="bar"><span style={{ width: `${draft.p * 100}%` }} /></div>
                    <button onClick={() => invoke("trailer_draft_cancel")}>Stop</button>
                  </div>
                )}
              </FitFrame>
              {!draft && <PreviewNote p={source} />}
              <div className="etl-tools">
                <button className="primary" disabled={!lines.length} onClick={() => play(lines[0].id, true)}>Play trailer</button>
                <button disabled={!lines.length || (!!draft && !draft.url)} onClick={makeDraft} title="A quick small render with the real colour, sound, music and graphics">Preview with sound and colour</button>
                {(line || draft?.url) && <button onClick={() => { setCur(null); setAll(false); setDraft(null); }}>Back to the full video</button>}
                <span className="sep" />
                {!line && !draft && (
                  <>
                    <button onClick={() => setIn(vref.current?.currentTime ?? 0)}>Mark start</button>
                    <button disabled={inPt === null || now <= inPt + 0.3} onClick={addMarked}>Mark end and add line</button>
                    {inPt !== null && <span className="muted small">from {fmt(inPt)}</span>}
                  </>
                )}
              </div>
            </div>

            <div className="tr-lines" aria-label="Trailer lines">
              {lines.length === 0 && (
                <p className="cue-empty">No lines yet. Press <strong>Find the strongest lines</strong> on the right, or play the video and use Mark start and Mark end to add your own.</p>
              )}
              {lines.map((l, i) => (
                <div key={l.id} className={`tr-line ${l.id === cur ? "on" : ""}`}>
                  <button className="tr-play" aria-label={`Play line ${i + 1}`} onClick={() => play(l.id, false)}>▶</button>
                  <div className="tr-body">
                    <textarea id={`tl-text-${l.id}`} rows={2} value={l.text} placeholder="Type the words that should come on screen" aria-label={`Words for line ${i + 1}`} onChange={(e) => edit(l.id, () => ({ text: e.target.value }))} />
                    <div className="tr-meta">
                      <span className="tr-trim">
                        <button aria-label="Start earlier" onClick={() => nudge(l.id, "start", -0.2)}>−</button>
                        <span>{fmt(l.start)}</span>
                        <button aria-label="Start later" onClick={() => nudge(l.id, "start", 0.2)}>+</button>
                      </span>
                      <span aria-hidden>to</span>
                      <span className="tr-trim">
                        <button aria-label="End earlier" onClick={() => nudge(l.id, "end", -0.2)}>−</button>
                        <span>{fmt(l.end)}</span>
                        <button aria-label="End later" onClick={() => nudge(l.id, "end", 0.2)}>+</button>
                      </span>
                      {l.why?.map((w) => <span key={w} className="tr-why">{w}</span>)}
                    </div>
                  </div>
                  <span className="tr-move">
                    <button className="link" aria-label="Move up" disabled={i === 0} onClick={() => move(i, -1)}>↑</button>
                    <button className="link" aria-label="Move down" disabled={i === lines.length - 1} onClick={() => move(i, 1)}>↓</button>
                    <button className="link" aria-label="Remove line" onClick={() => { setLines((ls) => ls.filter((x) => x.id !== l.id)); if (cur === l.id) setCur(null); }}>×</button>
                  </span>
                </div>
              ))}
            </div>
          </>
        )}
      </main>

      <section className="panel" aria-label="Trailer settings">
        <div className="group">
          <h2>Find the lines</h2>
          {engine ? (
            <>
              <div className="field-row">
                <label className="field">
                  <span>Preached in</span>
                  <select value={language} onChange={(e) => setLanguage(e.target.value)}>
                    <option value="en">English</option>
                    <option value="auto">Mixed / detect</option>
                    <option value="fr">French</option>
                    <option value="ha">Hausa</option>
                    <option value="yo">Yoruba</option>
                  </select>
                </label>
                <label className="field">
                  <span>Trailer length</span>
                  <select value={o.seconds} onChange={(e) => set("seconds", +e.target.value)}>
                    {[15, 30, 45, 60, 90].map((n) => <option key={n} value={n}>about {n} s</option>)}
                  </select>
                </label>
              </div>
              {run && busy ? (
                <div className="cap-progress">
                  <div className="bar"><span style={{ width: `${run.percent}%` }} /></div>
                  <p>{run.percent.toFixed(0)}% · {run.latest || busy}</p>
                  <button onClick={() => invoke("media_cancel")}>Stop</button>
                </div>
              ) : (
                <button className="primary wide" disabled={!video || !!busy} onClick={findLines}>{busy ?? "Find the strongest lines"}</button>
              )}
              <p className="save-hint">Twi isn't understood by the speech engine. For Twi, or a mix, use Mark start and Mark end under the video and type the words.</p>
            </>
          ) : needEngine}
        </div>

        <div className="group">
          <h2>Words on screen</h2>
          <div className="tpl-grid">
            {designs.map((t) => <TemplateTile key={t.id} tpl={t} selected={t.id === o.style} onPick={() => set("style", t.id)} />)}
          </div>
          <p className="tpl-desc">{designs.find((d) => d.id === o.style)?.description}</p>
          <p className="save-hint">To choose the big word yourself, put stars around it: when God *opens* a door.</p>
          <label className="field">
            <span>Size: {Math.round(o.scale * 100)}%</span>
            <input type="range" min={0.5} max={1.5} step={0.05} value={o.scale} onChange={(e) => set("scale", +e.target.value)} onDoubleClick={() => set("scale", 1)} />
          </label>
          <label className="field">
            <span>Position</span>
            <select value={o.position} onChange={(e) => set("position", e.target.value)}>
              <option value="lower">Lower part (clear of the face)</option>
              <option value="middle">Middle</option>
              <option value="top">Top</option>
              <option value="bottom">Bottom</option>
              {point(o.position) && <option value={o.position}>Where you put them</option>}
            </select>
          </label>
          <p className="save-hint">Or play a line and drag the words on the picture.</p>
          <label className="check"><input type="checkbox" checked={onlyThis} onChange={(e) => setOnlyThis(e.target.checked)} /> Dragging moves only that line</label>
          {lines.some((l) => l.position) && <button className="link" onClick={() => setLines((ls) => ls.map((l) => ({ ...l, position: null })))}>Put every line back in the same place</button>}
          <label className="field">
            <span>Darken behind the words: {Math.round(o.darken * 100)}%</span>
            <input type="range" min={0} max={0.7} step={0.05} value={o.darken} onChange={(e) => set("darken", +e.target.value)} />
          </label>
        </div>

        <div className="group">
          <h2>Picture</h2>
          <div className="btn-row" role="group" aria-label="Shape to preview">
            <button className={!o.tall ? "on" : ""} aria-pressed={!o.tall} onClick={() => set("tall", false)}>Wide 16:9</button>
            <button className={o.tall ? "on" : ""} aria-pressed={o.tall} onClick={() => set("tall", true)}>Tall 9:16</button>
          </div>
          <label className="check"><input type="checkbox" checked={o.bars} onChange={(e) => set("bars", e.target.checked)} /> Film bars on the wide version</label>
          <label className="check"><input type="checkbox" checked={o.grade} onChange={(e) => set("grade", e.target.checked)} /> Colour grade</label>
          {o.grade && (
            <>
              <div className="look-chips">
                {looks.map((l) => <button key={l.id} className={l.id === o.look ? "on" : ""} title={l.description} onClick={() => set("look", l.id)}>{l.name}</button>)}
              </div>
              <label className="field">
                <span>Strength: {Math.round(o.strength * 100)}%</span>
                <input type="range" min={0} max={2} step={0.05} value={o.strength} onChange={(e) => set("strength", +e.target.value)} />
              </label>
              <label className="check"><input type="checkbox" checked={o.auto} onChange={(e) => set("auto", e.target.checked)} /> Auto-correct exposure and colour</label>
            </>
          )}
        </div>

        <div className="group">
          <h2>Sound</h2>
          <label className="check"><input type="checkbox" checked={o.voice} onChange={(e) => set("voice", e.target.checked)} /> Clean up the voice</label>
          <p className="save-hint">Lowers rumble, hiss and fan noise and makes the voice clearer. It can't fully remove the echo of a big hall.</p>
          {o.music ? (
            <>
              <div className="file-row"><span title={o.music}>♪ {baseName(o.music)}</span><button className="link" onClick={() => set("music", null)}>Remove</button></div>
              <label className="field">
                <span>Music level: {Math.round(o.level * 100)}%</span>
                <input type="range" min={0.1} max={1} step={0.05} value={o.level} onChange={(e) => set("level", +e.target.value)} />
              </label>
              <p className="save-hint">The music drops by itself while the preacher speaks.</p>
            </>
          ) : (
            <button className="wide" onClick={async () => { const f = await pickFile("Choose music", ["mp3", "wav", "m4a", "aac", "flac", "aif", "aiff", "ogg"]); if (f) set("music", f); }}>Add music…</button>
          )}
        </div>

        <div className="group">
          <h2>Names (lower thirds)</h2>
          <LowerList
            list={o.lowers}
            set={(l) => set("lowers", l)}
            now={() => +at.toFixed(1)}
            clock={fmt}
            show={lines.length ? (l) => {
              const i = Math.max(0, starts.filter((s) => s <= l.at + 0.01).length - 1);
              play(lines[i].id, false);
            } : undefined}
          />
          <p className="save-hint">Times are in the finished trailer. Play the line where the name should come in, then press Add or Move to playhead.</p>
        </div>

        <div className="group">
          <h2>Graphics</h2>
          {o.overlays.map((v, i) => (
            <div key={i} className="tr-overlay">
              <div className="file-row"><span title={v.path}>{baseName(v.path)}</span><button className="link" onClick={() => set("overlays", o.overlays.filter((_, j) => j !== i))}>Remove</button></div>
              <div className="field-row">
                <label className="field"><span>Comes in at (s)</span><input type="number" min={0} step={0.5} value={v.start} onChange={(e) => set("overlays", o.overlays.map((x, j) => (j === i ? { ...x, start: Math.max(0, +e.target.value) } : x)))} /></label>
                <label className="field"><span>Background</span>
                  <select value={v.blend} onChange={(e) => set("overlays", o.overlays.map((x, j) => (j === i ? { ...x, blend: e.target.value as Overlay["blend"] } : x)))}>
                    <option value="alpha">See-through</option>
                    <option value="screen">Black (light leaks, dust)</option>
                  </select>
                </label>
              </div>
            </div>
          ))}
          <button className="wide" onClick={async () => {
            const f = await pickFile("Choose a graphic", MEDIA);
            // stock effects on black are usually MP4 (which can't be see-through)
            if (f) set("overlays", [...o.overlays, { path: f, start: 0, blend: /\.(mp4|mkv|jpe?g)$/i.test(f) ? "screen" : "alpha" }]);
          }}>Add a graphic…</button>
          <p className="save-hint">MOV, WebM or PNG. A MOGRT opens only in Premiere or After Effects: export it there as a MOV with a see-through background, then add it here. Graphics show in "Preview with sound and colour" and in the export.</p>
          <label className="field"><span>Closing card</span><input type="text" value={o.title} placeholder="Series or church name" onChange={(e) => set("title", e.target.value)} /></label>
          <label className="field"><span>Small line under it</span><input type="text" value={o.subtitle} placeholder="Sunday 9am, live on YouTube" onChange={(e) => set("subtitle", e.target.value)} /></label>
        </div>

        <div className="group export">
          <h2>Export</h2>
          <label className="check"><input type="checkbox" checked={o.wide} onChange={(e) => set("wide", e.target.checked)} /> Wide 1920×1080 (YouTube, TV)</label>
          <label className="check"><input type="checkbox" checked={o.alsoTall} onChange={(e) => set("alsoTall", e.target.checked)} /> Tall 1080×1920 (Reels, TikTok, Status)</label>
          <button className="primary wide" disabled={!lines.length || !(o.wide || o.alsoTall)} onClick={exportIt}>Export trailer…</button>
          {lines.length > 0 && <p className="save-hint">{lines.length} line{lines.length > 1 ? "s" : ""}, {fmt(total)} long. The tall version follows the preacher's face.</p>}
        </div>
      </section>
    </>
  );
}

const plain = (l: Line) => ({ path: l.path, start: l.start, end: l.end, text: l.text, words: l.words, focus: l.focus ?? null, position: l.position ?? null });
