"""Open the exported timeline the way Premiere / DaVinci do (FCP7 XML via OpenTimelineIO) and
check every clip sits where it was really recorded. check_xml.py SHOOT_DIR [--no-recorder]"""
import json, os, statistics, subprocess, sys
import opentimelineio as otio

d = os.path.abspath(sys.argv[1])
camera_mode = "--no-recorder" in sys.argv
T = json.load(open(os.path.join(d, "truth.json")))["files"]
xml = os.path.join(d, "timeline.xml")
recs = sorted(k for k, v in T.items() if v["kind"] == "recorder")
clips = sorted(k for k, v in T.items() if v["kind"] != "recorder")
cmd = ["/home/claude/target/release/joshgrade-media", "sync"]
if not camera_mode:
    for r in recs:
        cmd += ["--ref", os.path.join(d, r)]
cmd += [os.path.join(d, c) for c in clips] + ["--xml", xml, "--json", os.path.join(d, "result.json")]
subprocess.run(cmd, capture_output=True, check=True)
res = json.load(open(os.path.join(d, "result.json")))
synced = {os.path.relpath(m["clip"], d) for m in res["matches"] if m["reference"] and m["confidence"] not in ("none", "clock")}
by_clock = {os.path.relpath(m["clip"], d) for m in res["matches"] if m["confidence"] == "clock"}

tl = otio.adapters.read_from_file(xml)
if isinstance(tl, otio.schema.SerializableCollection):
    tl = [t for t in tl if isinstance(t, otio.schema.Timeline)][0]
fps = None
found = {}
for track in tl.tracks:
    for item in track:
        if not isinstance(item, otio.schema.Clip):
            continue
        ref = item.media_reference
        url = getattr(ref, "target_url", "") or ""
        path = url.replace("file://localhost", "").replace("file://", "")
        path = otio.url_utils.filepath_from_url(url) if url.startswith("file:") else path
        try:
            rel = os.path.relpath(os.path.realpath(path), os.path.realpath(d))
        except ValueError:
            continue
        r = item.range_in_parent()
        tstart = r.start_time.to_seconds()
        src_in = item.source_range.start_time.to_seconds()
        ar = getattr(ref, "available_range", None)
        if ar is not None:
            src_in -= ar.start_time.to_seconds()  # source times count from the file's timecode
        media_zero = tstart - src_in  # where the file's first frame would sit on the timeline
        found.setdefault(rel, []).append((track.kind, media_zero, r.duration.to_seconds()))

# every truthfully-timed file: timeline position of its start vs. real recording time
pairs = []
for rel, items in found.items():
    if rel in T and T[rel]["start"] is not None and (rel in synced or rel in recs):
        for kind, mz, dur in items:
            pairs.append((rel, kind, mz - T[rel]["start"]))
base = statistics.median(p[2] for p in pairs)
if "-v" in sys.argv:
    [print("  ", p[0], p[1], round(p[2], 3)) for p in sorted(pairs)]
bad = [(r, k, round((e - base) * 1000, 1)) for r, k, e in pairs if abs(e - base) > 1 / 24 + 0.005]
worst = max(abs(e - base) for _, _, e in pairs) * 1000
missing = [c for c in synced if c not in found]
others_on = [c for c in clips if T[c]["start"] is None and c in found]
print(f"{os.path.basename(d):6}: timeline items {sum(len(v) for v in found.values())}, synced files checked {len({p[0] for p in pairs})}, "
      f"worst error {worst:.1f} ms, more than a frame off: {len(bad)}, synced but missing from timeline: {len(missing)}, by-clock {len(by_clock)}, "
      f"other-event clips on timeline (after the end, unsynced): {len(others_on)}")
for b in bad[:8]:
    print("   OFF:", b)
