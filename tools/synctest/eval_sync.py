#!/usr/bin/env python3
"""Run JoshGrade's sync on a simulated shoot and score it against the ground truth.

eval_sync.py DIR [--no-recorder] [--bin PATH]  -> prints a score card, writes DIR/result.json
"""
import argparse, json, os, subprocess, sys, time, statistics

FRAME = 1 / 24  # one frame at 24 fps


def overlap(a, b):
    return max(0.0, min(a[0] + a[1], b[0] + b[1]) - max(a[0], b[0]))


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("dir")
    ap.add_argument("--no-recorder", action="store_true")
    ap.add_argument("--bin", default="/home/claude/target/release/joshgrade-media")
    ap.add_argument("--quiet", action="store_true")
    a = ap.parse_args()
    d = os.path.abspath(a.dir)
    truth = json.load(open(os.path.join(d, "truth.json")))
    F = truth["files"]
    recs = sorted(k for k, v in F.items() if v["kind"] == "recorder")
    clips = sorted(k for k, v in F.items() if v["kind"] != "recorder")
    cmd = [a.bin, "sync"]
    if not a.no_recorder:
        for r in recs:
            cmd += ["--ref", os.path.join(d, r)]
    cmd += [os.path.join(d, c) for c in clips]
    out_json = os.path.join(d, "result.json")
    cmd += ["--json", out_json]
    t = time.time()
    env = dict(os.environ, JOSHGRADE_LINKS=os.path.join(d, "links.json"))
    p = subprocess.run(cmd, capture_output=True, text=True, env=env)
    secs = time.time() - t
    if p.returncode != 0:
        print(p.stderr[-3000:])
        sys.exit(1)
    rep = json.load(open(out_json))
    rel = lambda path: os.path.relpath(path, d)
    ref_names = [rel(r["path"]) for r in rep["references"]]
    positions = rep.get("positions") or [0.0] * len(ref_names)

    # what should be placeable by sound: shares >= 6 s with the recorder, or (through other
    # clips) with something that is
    cover = [(F[r]["start"], F[r]["dur"]) for r in recs] if not a.no_recorder else []
    can = {c: False for c in clips}
    for c in clips:
        v = F[c]
        if v["start"] is not None and any(overlap((v["start"], v["dur"]), r) >= 6 for r in cover):
            can[c] = True
    changed = True
    while changed:
        changed = False
        for c in clips:
            v = F[c]
            if can[c] or v["start"] is None:
                continue
            for o in clips:
                w = F[o]
                if o == c or w["start"] is None or w.get("cam") == v.get("cam"):
                    continue
                if overlap((v["start"], v["dur"]), (w["start"], w["dur"])) >= 6 and (can[o] or a.no_recorder):
                    can[c] = True
                    changed = True
                    break

    rows = []
    stats = dict(correct=0, off=0, wrong=0, missed=0, false_pos=0, clock_ok=0, clock_bad=0, unplaceable_ok=0, total=len(clips))
    glob_pred = {}
    for m in rep["matches"]:
        c = rel(m["clip"])
        if c not in F or F[c]["kind"] == "recorder":
            continue
        v = F[c]
        placed = m["reference"] is not None and m["confidence"] != "none"
        status = ""
        err = None
        if placed:
            r = rel(m["reference"])
            ri = ref_names.index(r) if r in ref_names else None
            if v["start"] is None:
                status = "FALSE (other event placed)"
                stats["false_pos"] += 1
            elif r == c:
                status = "anchor"
                stats["correct"] += 1
            else:
                rv = F[r]
                pred = rv["start"] + m["offset"] * (1 + rv["ppm"] * 1e-6)
                err = pred - v["start"]
                if m["confidence"] == "clock":
                    if abs(err) <= 1.5:
                        status = "by clock (approx)"
                        stats["clock_ok"] += 1
                    else:
                        status = "WRONG (by clock)"
                        stats["clock_bad"] += 1
                elif abs(err) <= FRAME:
                    status = "ok"
                    stats["correct"] += 1
                elif abs(err) <= 0.1:
                    status = "OFF 1-2 frames"
                    stats["off"] += 1
                else:
                    status = "WRONG"
                    stats["wrong"] += 1
            if ri is not None:
                glob_pred[c] = positions[ri] + m["offset"]
        else:
            if v["start"] is None:
                status = "ok (other event, left out)"
                stats["unplaceable_ok"] += 1
            elif can[c]:
                status = "MISSED"
                stats["missed"] += 1
            else:
                status = "ok (nothing to sync with)"
                stats["unplaceable_ok"] += 1
        rows.append((c, v["start"], v["dur"], m["confidence"], m["score"], err, status))

    # whole-timeline check: clips keep the right gaps between them across the whole timeline
    diffs = [glob_pred[c] - F[c]["start"] for c in glob_pred if F[c]["start"] is not None]
    timeline_bad = 0
    if diffs:
        med = statistics.median(diffs)
        timeline_bad = sum(1 for x in diffs if abs(x - med) > 2.0)

    if not a.quiet:
        for c, s, dur, conf, score, err, status in sorted(rows, key=lambda r: (r[1] is None, r[1] or 0)):
            e = f"{err * 1000:+8.1f}ms" if err is not None else "          "
            ss = f"{s:7.1f}" if s is not None else "   -   "
            print(f"  {c:24} t={ss} len={dur:6.1f} {conf:6} {score:.2f} {e}  {status}")
    should = sum(1 for c in clips if can[c])
    stats.update(placeable=should, seconds=round(secs, 1), timeline_bad=timeline_bad)
    print(f"{os.path.basename(d):6}: placeable {should:2}, synced {stats['correct']:2}, off {stats['off']}, WRONG {stats['wrong']}, "
          f"MISSED {stats['missed']}, by-clock {stats['clock_ok']} (bad {stats['clock_bad']}), FALSE {stats['false_pos']}, "
          f"timeline-misplaced {timeline_bad}, time {secs:.0f}s")
    json.dump(stats, open(os.path.join(d, "score.json"), "w"))


if __name__ == "__main__":
    main()
