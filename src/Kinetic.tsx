/** One line of big text, placed by the app's title engine (the same numbers the export burns in). */
export type KRow = { text: string; font: string; italic: boolean; px: number; spacing: number; x?: number; y: number; cap: number; color: string; hollow: boolean; at: number; enter: "rise" | "slam" };
export type KBlock = { start: number; end: number; rows: KRow[] };

export function KineticView({ blocks, t, w, h }: { blocks: KBlock[]; t: number; w: number; h: number }) {
  const i = blocks.findIndex((b) => t >= b.start && t < b.end);
  if (i < 0) return null;
  const b = blocks[i];
  return (
    <svg className="kinetic" viewBox={`0 0 ${w} ${h}`} aria-hidden>
      {b.rows.map((r, k) =>
        t >= r.at ? (
          <text
            key={`${i}-${k}`}
            className={`k-${r.enter}`}
            x={(r.x ?? w / 2) + r.spacing / 2}
            y={r.y + r.cap / 2}
            textAnchor="middle"
            fontFamily={`"${r.font}"`}
            fontStyle={r.italic ? "italic" : "normal"}
            fontSize={r.px}
            letterSpacing={r.spacing}
            fill={r.hollow ? "none" : r.color}
            stroke={r.hollow ? r.color : "none"}
            strokeWidth={r.hollow ? Math.min(w, h) * 0.0032 : 0}
            opacity={r.hollow ? 0.7 : 1}
          >
            {r.text}
          </text>
        ) : null,
      )}
    </svg>
  );
}

const row = (text: string, y: number, px: number, at: number, o: Partial<KRow> = {}): KRow => ({ text, font: "Anton", italic: false, px, spacing: 0, y, cap: px * 0.86, color: "#fff", hollow: false, at, enter: "rise", ...o });
const small = (text: string, y: number, at: number): KRow => row(text, y, 15, at, { font: "Bebas Neue", cap: 10.5, spacing: 1.5 });

/** Little sample of each design for its tile (104 × 62). */
export const KSAMPLE: Record<string, KBlock[]> = {
  "sermon-impact": [{ start: 0, end: 2.7, rows: [small("WHEN GOD", 14, 0), row("SPEAKS", 38, 33, 0.7)] }],
  "sermon-gold": [{ start: 0, end: 2.7, rows: [small("WHEN GOD", 14, 0), row("SPEAKS", 38, 33, 0.7, { color: "#F4C04E" })] }],
  "sermon-echo": [{ start: 0, end: 2.7, rows: [row("SPEAKS", 12, 18, 0.5, { hollow: true }), row("SPEAKS", 31, 18, 0.3, { enter: "slam" }), row("SPEAKS", 50, 18, 0.7, { hollow: true })] }],
  "sermon-slam": ["WHEN", "GOD", "SPEAKS"].map((x, i) => ({ start: i * 0.8, end: i === 2 ? 2.7 : (i + 1) * 0.8, rows: [row(x, 31, x.length > 4 ? 37 : 42, i * 0.8, { enter: "slam" })] })),
  "sermon-elegant": [{ start: 0, end: 2.7, rows: [row("when God", 14, 15, 0, { font: "DM Serif Display", italic: true, color: "#F1DFBE", cap: 10 }), row("SPEAKS", 38, 38, 0.7, { font: "Bebas Neue", cap: 26, spacing: 2 })] }],
};
