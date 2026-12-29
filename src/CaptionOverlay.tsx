import { useEffect, useRef, useState } from "react";
import { CaptionView, Cue, Template } from "./CaptionTemplates";
import { KBlock, KineticView } from "./Kinetic";

/** The caption on screen at `t`; when the player is stopped between two, the nearest one, so a design can always be seen. */
function pickAt(list: { start: number; end: number }[], t: number, stopped: boolean) {
  const i = list.findIndex((c) => t >= c.start && t < c.end);
  if (i >= 0 || !stopped || !list.length) return { i, t };
  const n = list.findIndex((c) => c.start >= t);
  const k = n < 0 ? list.length - 1 : n;
  return { i: k, t: list[k].end - 0.02 };
}

/**
 * Captions over the player. It keeps its own clock (every screen refresh, not the player's four
 * ticks a second) and redraws only when something on screen changes.
 */
export function CaptionOverlay({ clock, tpl, cues, blocks, vw, vh, frameW, frameH, scale, position }: {
  /** Where the video is, and whether it stands still. Null = no video yet. */
  clock: () => { t: number; stopped: boolean } | null;
  tpl: Template; cues: Cue[]; blocks: KBlock[]; vw: number; vh: number; frameW: number; frameH: number; scale: number; position: string;
}) {
  const kinetic = tpl.mode === "kinetic";
  const [at, setAt] = useState({ i: -1, t: 0 });
  const last = useRef("");
  const read = useRef(clock);
  read.current = clock;
  useEffect(() => {
    let raf = 0;
    last.current = "";
    const tick = () => {
      const v = read.current();
      if (v) {
        const n = pickAt(kinetic ? blocks : cues, v.t, v.stopped);
        let sig = `${n.i}`;
        if (n.i >= 0) {
          if (kinetic) sig += `:${blocks[n.i].rows.filter((r) => n.t >= r.at).length}`;
          else if (tpl.mode === "karaoke") sig += `:${n.t.toFixed(2)}`;
          else if (tpl.mode !== "static") {
            const c = cues[n.i];
            const words = c.words.length === c.text.split(/\s+/).filter(Boolean).length;
            // edited text is timed by length, so it can change at any moment
            sig += words ? `:${c.words.filter((w) => n.t >= w.start).length}` : `:${n.t.toFixed(1)}`;
          }
        }
        if (sig !== last.current) {
          last.current = sig;
          setAt(n);
        }
      }
      raf = requestAnimationFrame(tick);
    };
    raf = requestAnimationFrame(tick);
    return () => cancelAnimationFrame(raf);
  }, [kinetic, tpl.mode, cues, blocks]);
  if (at.i < 0) return null;
  if (kinetic) return <KineticView blocks={blocks} t={at.t} w={vw} h={vh} />;
  return cues[at.i] ? <CaptionView tpl={tpl} cue={cues[at.i]} t={at.t} frameW={frameW} frameH={frameH} scale={scale} position={position} cueKey={at.i} /> : null;
}
