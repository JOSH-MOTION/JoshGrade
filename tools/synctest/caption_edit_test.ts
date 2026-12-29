import { Cue, Word, add, drag, joinNext, remove, setText, shiftAll, split, stretchAll, wordsOf } from "../../src/captionEdit";
let bad = 0;
const ok = (n: string, c: unknown, x: unknown = "") => { if (!c) bad++; console.log(c ? "PASS" : "FAIL", n, c ? "" : JSON.stringify(x)); };
const W = (t: string, s: number, e: number): Word => ({ text: t, start: s, end: e, prob: 1 });
const mk = (text: string, s: number, e: number): Cue => { const w = text.split(" "); const d = (e - s) / w.length; return { start: s, end: e, text, words: w.map((x, i) => W(x, s + i * d, s + i * d + d)) }; };
const cues = [mk("God bless you all", 0, 2), mk("my name is Smith", 2, 4), mk("from the prayer network", 4, 6), mk("welcome", 9, 10)];
const sane = (c: Cue[]) => c.every((x, i) => x.end - x.start > 0.15 && (!i || x.start >= c[i - 1].end - 1e-6) && x.words.every((w) => w.start >= x.start - 1e-6 && w.end <= x.end + 1e-6 && w.end >= w.start - 1e-9));
let r = setText(cues[1], "my name is Prophet Smith");
ok("a word put in keeps the others where they were", r.words.length === 5 && r.words[1].start === 2.5 && r.words[4].start === cues[1].words[3].start && r.words[3].start < r.words[4].start, r.words);
r = setText(cues[1], "My name's Smyth");
ok("changed words take over the time", r.words.length === 3 && r.words[0].start === 2 && r.words[2].end === 4, r.words);
ok("emptied and typed again", setText(setText(cues[1], ""), "hello there").words.length === 2);
let t = cues; for (const s of ["my name is Smit", "my name is Smi", "my name is Kofi", "my name is Kofi B"]) t = t.map((c, i) => (i === 1 ? setText(c, s) : c));
ok("typing letter by letter stays sane", sane(t) && t[1].words.length === 5, t[1]);
for (const [i, how, d] of [[1, "move", 0.7], [1, "move", -0.7], [1, "move", 50], [1, "move", -50], [0, "move", -3], [1, "start", -5], [1, "start", 5], [1, "end", 5], [1, "end", -5], [3, "end", 90], [2, "move", 2]] as const) {
  const v = drag(cues, i, how, d, false, 12); ok(`${how} ${d} on ${i}`, sane(v) && v.length === 4 && v[3].end <= 12, v.map((c) => [c.start, c.end]));
}
let v = drag(cues, 1, "move", 0.7, false);
ok("the next one gives way, the one before stays", v[1].start === 2.7 && v[2].start === 4.7 && v[2].end === 6 && v[0].end === 2 && v[1].words[0].brk === 1 && v[2].words[0].brk === 1 && v[0].words[3].hold === 2, v);
v = drag(cues, 1, "move", 1.5, true);
ok("later ones move too", v[1].start === 3.5 && v[2].start === 5.5 && v[3].start === 10.5 && sane(v));
v = shiftAll(cues, -0.5); ok("never before the start", v[0].start === 0);
v = shiftAll(cues, 0.5); ok("all later", v[3].start === 9.5 && v[3].words[0].start === 9.5);
v = stretchAll(cues, 0.5); ok("all faster", v[3].start === 4.5 && v[0].start === 0);
v = split(cues, 1, 3.1); ok("split at the playhead", v.length === 5 && v[1].text === "my name" && v[2].text === "is Smith" && v[2].start === 3 && sane(v), v);
v = joinNext(v, 1); ok("and join again", v.length === 4 && v[1].text === "my name is Smith" && v[1].end === 4 && sane(v), v[1]);
v = remove(cues, 1); ok("remove", v.length === 3 && v[0].end === 2 && v[1].start === 4);
for (const at of [7, 3, 10.5, 0.1]) { const [a, i] = add(cues, at, "New caption", 12); ok(`add at ${at}`, a.length === 5 && a[i].text === "New caption" && sane(a), a.map((c) => [c.start, c.end, c.text])); }
ok("words follow", wordsOf(cues).length === 13);
process.exit(bad ? 1 : 0);
