import { useCallback, useEffect, useRef, useState } from "react";
import { invoke } from "@tauri-apps/api/core";
import { CapStyle } from "./CaptionPanel";
import { Cue, Grab, Word, add, drag, joinNext, remove, setText, shiftAll, split, stretchAll, wordsOf } from "./captionEdit";
import { KBlock } from "./Kinetic";

/**
 * The captions of one video: built from its words for the chosen design, and changed by hand.
 * `rev` changes when the words come from somewhere else (a new transcript, another video, a
 * different cut); the user's own changes are written back to the words through `save`.
 */
export function useCaptions({ words, rev, style, w, h, length, save, before, toast }: {
  words: Word[] | undefined; rev: string; style: CapStyle; w: number; h: number; length: number;
  save: (w: Word[]) => void;
  /** Called with the captions as they were, just before a change is kept (for undo). */
  before?: () => void;
  toast: (t: string) => void;
}) {
  const [cues, setCues] = useState<Cue[]>([]);
  const [past, setPast] = useState<Cue[][]>([]);
  const [later, setLater] = useState(false);
  const live = useRef({ words, cues });
  live.current = { words, cues };
  const { tplId, scale, position, lines, wordsAt, templates } = style;
  const tpl = templates.find((t) => t.id === tplId);

  const build = useCallback((width: number, height: number, list?: Word[]) =>
    invoke<Cue[]>("caption_cues", { words: list ?? live.current.words ?? [], template: tplId, width, height, scale, lines, wordsAtOnce: wordsAt }),
  [tplId, scale, lines, wordsAt]);

  useEffect(() => setPast([]), [rev]);
  const shown = useRef("");
  useEffect(() => {
    if (!live.current.words) {
      setCues([]);
      return;
    }
    let off = false;
    // the first time at once; while something is being dragged, when it settles
    const t = setTimeout(() => {
      build(w, h).then((c) => { if (!off) { setCues(c ?? []); shown.current = rev; } }).catch((e) => toast(`Couldn't build the captions: ${e}`));
    }, shown.current ? 60 : 0);
    return () => {
      off = true;
      clearTimeout(t);
    };
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [rev, build, w, h]);

  const [blocks, setBlocks] = useState<KBlock[]>([]);
  useEffect(() => {
    if (tpl?.mode !== "kinetic" || !cues.length) {
      setBlocks([]);
      return;
    }
    let off = false;
    const t = setTimeout(() => {
      invoke<KBlock[]>("kinetic_layout", { cues, design: tpl.id, width: w, height: h, scale, position }).then((b) => !off && setBlocks(b ?? [])).catch((e) => toast(`Couldn't draw this design: ${e}`));
    }, 80);
    return () => {
      off = true;
      clearTimeout(t);
    };
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [tpl?.id, tpl?.mode, cues, w, h, scale, position]);

  const typing = useRef({ i: -1, at: 0 });
  const change = (next: Cue[], from = live.current.cues) => {
    if (next === from) return;
    typing.current.i = -1;
    before?.();
    setPast((p) => [...p.slice(-80), from]);
    setCues(next);
    save(wordsOf(next));
  };
  const base = useRef<Cue[] | null>(null);
  return {
    cues, blocks, tpl, build, later, setLater,
    canUndo: past.length > 0,
    undo: () => {
      const p = past[past.length - 1];
      if (!p) return;
      setPast((x) => x.slice(0, -1));
      setCues(p);
      save(wordsOf(p));
    },
    text: (i: number, text: string) => {
      // one undo for a run of typing in the same caption
      const same = typing.current.i === i && performance.now() - typing.current.at < 4000;
      const from = live.current.cues;
      if (!same) {
        before?.();
        setPast((p) => [...p.slice(-80), from]);
      }
      typing.current = { i, at: performance.now() };
      const next = from.map((c, j) => (j === i ? setText(c, text) : c));
      setCues(next);
      save(wordsOf(next));
    },
    grab: (i: number, how: Grab, d: number, done: boolean) => {
      base.current ??= live.current.cues;
      const from = base.current;
      const next = drag(from, i, how, d, later, length);
      if (!done) return setCues(next);
      base.current = null;
      change(next, from);
    },
    startAt: (i: number, t: number) => change(drag(live.current.cues, i, "move", t - live.current.cues[i].start, later, length)),
    shift: (d: number) => change(shiftAll(live.current.cues, d)),
    stretch: (k: number) => change(stretchAll(live.current.cues, k)),
    split: (i: number, t: number) => change(split(live.current.cues, i, t)),
    join: (i: number) => change(joinNext(live.current.cues, i)),
    remove: (i: number) => change(remove(live.current.cues, i)),
    add: (t: number) => {
      const [next, i] = add(live.current.cues, t, "New caption", length);
      change(next);
      return i;
    },
  };
}
export type Captions = ReturnType<typeof useCaptions>;

/** Buttons for the chosen caption, and for all of them. */
export function CaptionTools({ c, sel, setSel, now }: { c: Captions; sel: number | null; setSel: (i: number | null) => void; now: () => number }) {
  const cue = sel !== null ? c.cues[sel] : undefined;
  return (
    <>
      <button disabled={!cue} onClick={() => cue && c.startAt(sel!, now())} title="Move the chosen caption so it starts at the playhead">Start at playhead</button>
      <button disabled={!cue || cue.words.length < 2} onClick={() => c.split(sel!, now())} title="Cut this caption in two (S)">Split</button>
      <button disabled={!cue || sel === c.cues.length - 1} onClick={() => c.join(sel!)} title="Join it with the next caption">Join next</button>
      <button disabled={!cue} onClick={() => { c.remove(sel!); setSel(null); }} title="Delete this caption">Delete</button>
      <button onClick={() => setSel(c.add(now()))} title="A new caption at the playhead">Add caption</button>
      <label className="check tml-check" title="Moving a caption also moves every caption after it"><input type="checkbox" checked={c.later} onChange={(e) => c.setLater(e.target.checked)} /> Move later ones too</label>
      <span className="sep" />
      <span className="tml-all" role="group" aria-label="All captions">
        <span className="muted">All:</span>
        <button disabled={!c.cues.length} onClick={() => c.shift(-0.1)} title="All captions 0.1 s earlier">0.1 s earlier</button>
        <button disabled={!c.cues.length} onClick={() => c.shift(0.1)} title="All captions 0.1 s later">0.1 s later</button>
        <button disabled={!c.cues.length} onClick={() => c.stretch(1 / 1.01)} title="All captions run 1% faster, from the first one">Faster</button>
        <button disabled={!c.cues.length} onClick={() => c.stretch(1.01)} title="All captions run 1% slower, from the first one">Slower</button>
      </span>
    </>
  );
}
