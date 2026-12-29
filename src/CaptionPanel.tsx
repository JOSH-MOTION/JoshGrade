import { ReactNode } from "react";
import { Template, TemplateTile } from "./CaptionTemplates";
import { point } from "./Place";

export type ModelState = { id: string; label: string; size_mb: number; description: string; downloaded: boolean };
const LANGS = [["auto", "Detect automatically"], ["en", "English"], ["fr", "French"], ["es", "Spanish"], ["pt", "Portuguese"], ["de", "German"], ["it", "Italian"], ["nl", "Dutch"], ["ar", "Arabic"], ["sw", "Swahili"], ["yo", "Yoruba"], ["ha", "Hausa"], ["zh", "Chinese"], ["ja", "Japanese"], ["ko", "Korean"], ["hi", "Hindi"], ["ru", "Russian"]];

/** Caption settings, shared by Auto captions and the Timeline so both always look the same. */
export type CapStyle = {
  models: ModelState[]; model: string; setModel: (v: string) => void; engineDownload: ReactNode;
  language: string; setLanguage: (v: string) => void; translate: boolean; setTranslate: (v: boolean) => void;
  templates: Template[]; tplId: string; setTplId: (v: string) => void;
  scale: number; setScale: (v: number) => void; position: string; setPosition: (v: string) => void;
  lines: number; setLines: (v: number) => void; wordsAt: number; setWordsAt: (v: number) => void;
};

export function EngineGroup({ c, children }: { c: CapStyle; children: ReactNode }) {
  return (
    <div className="group">
      <h2>Caption engine</h2>
      <div className="models" role="radiogroup" aria-label="Caption engine">
        {c.models.map((m) => (
          <button key={m.id} role="radio" aria-checked={c.model === m.id} className={`model ${c.model === m.id ? "on" : ""}`} onClick={() => c.setModel(m.id)}>
            <span className="m-top">
              <strong>{m.label}</strong>
              <span className="m-size">{m.downloaded ? "Ready" : `${m.size_mb} MB`}</span>
            </span>
            <span className="m-desc">{m.description}</span>
          </button>
        ))}
      </div>
      {c.engineDownload}
      <label className="field">
        <span>Spoken language</span>
        <select value={c.language} onChange={(e) => c.setLanguage(e.target.value)}>{LANGS.map(([id, n]) => <option key={id} value={id}>{n}</option>)}</select>
      </label>
      <label className="check">
        <input type="checkbox" checked={c.translate} onChange={(e) => c.setTranslate(e.target.checked)} />
        Translate the captions into English
      </label>
      <p className="save-hint">Twi, Ga and Ewe aren't supported by the speech engine yet. English (including Ghanaian English) works well.</p>
      {children}
    </div>
  );
}

export function DesignGroup({ c }: { c: CapStyle }) {
  const tpl = c.templates.find((t) => t.id === c.tplId);
  return (
    <div className="group">
      <h2>Caption template</h2>
      {[...new Set(c.templates.map((t) => t.category))].map((cat) => (
        <div key={cat}>
          <h3 className="tpl-cat">{cat}</h3>
          <div className="tpl-grid">
            {c.templates.filter((t) => t.category === cat).map((t) => (
              <TemplateTile key={t.id} tpl={t} selected={t.id === c.tplId} onPick={() => c.setTplId(t.id)} />
            ))}
          </div>
        </div>
      ))}
      <p className="tpl-desc">{tpl?.description}</p>
      <div className="field-row">
        <label className="field">
          <span>Size: {Math.round(c.scale * 100)}%</span>
          <input type="range" min={0.6} max={1.6} step={0.05} value={c.scale} onChange={(e) => c.setScale(+e.target.value)} onDoubleClick={() => c.setScale(1)} />
        </label>
      </div>
      <div className="field-row">
        <label className="field">
          <span>Position</span>
          <select value={c.position} onChange={(e) => c.setPosition(e.target.value)}>
            <option value="">Template default</option>
            <option value="bottom">Bottom</option>
            <option value="lower">Lower third (clear of TikTok / Reels buttons)</option>
            <option value="middle">Middle</option>
            <option value="top">Top</option>
            {point(c.position) && <option value={c.position}>Where you put them</option>}
          </select>
        </label>
      </div>
      <p className="save-hint">Or drag the words on the video to where you want them.</p>
      <div className="field-row">
        <label className="field">
          <span>Lines</span>
          <select value={c.lines} onChange={(e) => c.setLines(+e.target.value)}>
            <option value={0}>Template default</option>
            <option value={1}>1 line</option>
            <option value={2}>2 lines</option>
          </select>
        </label>
        <label className="field">
          <span>Words at a time</span>
          <select value={c.wordsAt} onChange={(e) => c.setWordsAt(+e.target.value)}>
            <option value={0}>Template default</option>
            {[1, 2, 3, 4, 6].map((n) => <option key={n} value={n}>{n}</option>)}
          </select>
        </label>
      </div>
      <p className="save-hint">Your corrections and timing stay when you change the design.</p>
    </div>
  );
}
