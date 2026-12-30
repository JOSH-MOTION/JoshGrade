"""Colours in a Timeline export: files that say their colours in different ways, straight, through a
colour table that changes nothing, laid over, and in transitions, must come out as they went in, and
every frame must carry the same label. Env: CUT_BIN, optional JOSHGRADE_FFMPEG_DIR."""
import json, os, subprocess, sys, tempfile
import numpy as np
from PIL import Image
D = tempfile.mkdtemp(); os.chdir(D); BIN = os.environ["CUT_BIN"]; good = True
def ff(*a): return subprocess.run(["ffmpeg", "-y", "-v", "error", *a], check=True, capture_output=True).stdout
def ok(n, c, x=""): global good; good &= bool(c); print("PASS" if c else "FAIL", n, x)
W, H = 1280, 720
patch = [(200, 60, 50), (60, 170, 70), (50, 80, 190), (224, 172, 140), (120, 72, 48), (230, 200, 60), (128, 128, 128), (20, 20, 20), (235, 235, 235), (90, 180, 190), (180, 90, 160), (70, 110, 60)]
im = np.zeros((H, W, 3), np.uint8)
for i, c in enumerate(patch): im[(i // 4) * 240:(i // 4) * 240 + 240, (i % 4) * 320:(i % 4) * 320 + 320] = c
Image.fromarray(im).save("p.png"); Image.fromarray(im).save("p.jpg", quality=97, subsampling=0)
TAG = lambda m, r="tv": f"setparams=range={r}:colorspace={m}:color_primaries={'unknown' if m == 'unknown' else 'bt709'}:color_trc={'unknown' if m == 'unknown' else 'bt709'}"
def clip(name, matrix, tag, rng="tv", size=None, pix="yuv420p"):
    ff("-loop", "1", "-t", "3", "-r", "25", "-i", "p.png", "-f", "lavfi", "-t", "3", "-i", "sine", "-vf", (f"scale={size}," if size else "") + f"scale=out_color_matrix={matrix}:out_range={rng},format={pix},{TAG(tag, rng)}", "-c:v", "libx264", "-crf", "6", "-c:a", "aac", name)
clip("c709.mp4", "bt709", "bt709"); clip("cnone.mp4", "bt709", "unknown"); clip("csd.mp4", "bt601", "smpte170m", size="640:360"); clip("cfull.mp4", "bt709", "bt709", "pc", pix="yuvj420p")
def job(name, x): json.dump(x, open(name, "w")); return name
def run(*a):
    r = subprocess.run([BIN, *a], capture_output=True, text=True)
    if r.returncode: raise SystemExit(r.stderr[-800:])
    return r.stdout
open("id.cube", "w").write("LUT_3D_SIZE 2\n" + "\n".join(f"{r} {g} {b}" for b in (0, 1) for g in (0, 1) for r in (0, 1)) + "\n")
def seen(out, t):
    a = np.frombuffer(ff("-ss", f"{t}", "-i", out, "-frames:v", "1", "-vf", "scale=in_color_matrix=bt709:in_range=tv,format=rgb24", "-f", "rawvideo", "-"), np.uint8)
    n = a.size // 3; w = int(round((n * 16 / 9) ** .5)); a = a.reshape(-1, w, 3).astype(float); h = a.shape[0]
    return [a[(i // 4) * h // 3 + h // 12:(i // 4) * h // 3 + h // 4, (i % 4) * w // 4 + w // 16:(i % 4) * w // 4 + 3 * w // 16].mean((0, 1)) for i in range(12)]
off = lambda s: max(float(np.abs(a - np.array(b)).max()) for a, b in zip(s, patch))
labels = lambda f: set(subprocess.check_output(["ffprobe", "-v", "error", "-select_streams", "v", "-show_entries", "frame=pix_fmt,color_range,color_space,color_primaries,color_transfer", "-of", "csv=p=0", f], text=True).replace(",\n", "\n").split())
base = {"main": 0, "tall": False, "voice": False, "captions": None, "lowers": [], "overs": [], "tracks": [], "luts": []}
for f in ("c709", "cnone", "csd", "cfull"):
    sc = json.loads(run("json", "videos", job("a.json", {"paths": [f"{D}/{f}.mp4"]}))); cut = lambda a, b, **k: {"start": a, "end": b, "camera": 0, "fx": [], "ops": [], **k}
    over = lambda p, s: {"path": f"{D}/{p}", "info": {**sc["sources"][0]["info"], "path": f"{D}/{p}", "duration": 0}, "from": 0, "start": s, "len": .5, "ops": [], "fx": [], "vol": 0}
    spec = {**base, "cuts": [cut(0, 1), cut(1, 2, into={"kind": "dissolve", "len": .4}), cut(2, 3, ops=[{"k": "vig", "v": [0, .9]}])], "luts": [None, f"{D}/id.cube", None], "overs": [over("p.jpg", 0), over("p.png", 2.4)]}
    run("json", "render", job("b.json", {"scene": sc, "spec": spec}), "o.mp4"); l = labels("o.mp4")
    r = {"photo jpg": off(seen("o.mp4", .24)), "as it is": off(seen("o.mp4", .8)), "dissolve": off(seen("o.mp4", 1.2)), "colour table": off(seen("o.mp4", 1.7)), "dark edges (none)": off(seen("o.mp4", 2.2)), "picture png": off(seen("o.mp4", 2.6))}
    ok(f"{f}: colours kept", max(r.values()) <= 4, {k: round(v, 1) for k, v in r.items()}); ok(f"{f}: one label", len(l) == 1 and "bt709" in str(l) and "tv" in str(l), l)
# colours chosen for words must come out as chosen: a gold caption box on a grey picture
ff("-f", "lavfi", "-i", "color=c=gray:s=1280x720:r=25:d=2", "-f", "lavfi", "-t", "2", "-i", "sine", "-vf", f"scale=out_color_matrix=bt709:out_range=tv,format=yuv420p,{TAG('bt709')}", "-c:v", "libx264", "-c:a", "aac", "grey.mp4")
sc = json.loads(run("json", "videos", job("a.json", {"paths": [f"{D}/grey.mp4"]})))
for want in ("#D8402F", "#E9B825", "#286EF0"):
    run("json", "render", job("b.json", {"scene": sc, "spec": {**base, "cuts": [{"start": 0, "end": 2, "camera": 0, "fx": [], "ops": []}], "lowers": [{"name": "MMMMMMMMMM", "role": "MMMMMMMMMMMMMMMMMMMM", "design": "box", "side": "left", "color": want, "start": 0, "len": 2, "scale": 1.6}]}}), "o.mp4")
    a = np.frombuffer(ff("-ss", "1", "-i", "o.mp4", "-frames:v", "1", "-vf", "scale=in_color_matrix=bt709:in_range=tv,format=rgb24", "-f", "rawvideo", "-"), np.uint8).reshape(720, 1280, 3).astype(int)
    c = np.array([int(want[i:i + 2], 16) for i in (1, 3, 5)]); n = int((abs(a - c).max(2) <= 4).sum()); ok(f"name in {want} comes out in that colour", n > 3000, f"{n} points")
# the Edit tab: clips of every kind joined, with and without a colour table
MEDIA = os.path.join(os.path.dirname(os.path.dirname(BIN)), "joshgrade-media")
for lut in ([], ["--lut", f"{D}/id.cube"]):
    r = subprocess.run([MEDIA, "edit", f"{D}/e.mp4", *[f"{D}/{f}.mp4@0-1" for f in ("c709", "cnone", "csd", "cfull")], *lut], capture_output=True, text=True)
    if r.returncode: raise SystemExit(r.stderr[-800:])
    v = [round(off(seen("e.mp4", t)), 1) for t in (.5, 1.5, 2.5, 3.5)]; ok("Edit export" + (" with a colour table" if lut else ""), max(v) <= 5 and len(labels("e.mp4")) == 1, (v, labels("e.mp4")))
# HDR from a phone: grey stays grey, paper white near white, nothing cut off
a, b, c = 0.17883277, 0.28466892, 0.55991073
steps = [.1, .25, .38, .5, .6, .7, .75, .85, 1.0, .3, .45, .55]
raw = np.zeros((3, H, W), np.uint16)
for i, v in enumerate(steps): raw[:, (i // 4) * 240:(i // 4) * 240 + 240, (i % 4) * 320:(i % 4) * 320 + 320] = int(v * 1023)
raw.tofile("h.rgb")
subprocess.run(["ffmpeg", "-y", "-v", "error", "-f", "rawvideo", "-pix_fmt", "gbrp10le", "-s", f"{W}x{H}", "-stream_loop", "49", "-r", "25", "-i", "h.rgb", "-f", "lavfi", "-t", "2", "-i", "sine", "-vf", "scale=out_color_matrix=bt2020:out_range=tv,format=yuv420p10le,setparams=range=tv:colorspace=bt2020nc:color_primaries=bt2020:color_trc=arib-std-b67", "-c:v", "libx265", "-x265-params", "log-level=error", "-crf", "8", "-c:a", "aac", "hlg.mp4"], check=True)
sc = json.loads(run("json", "videos", job("a.json", {"paths": [f"{D}/hlg.mp4"]}))); run("json", "render", job("b.json", {"scene": sc, "spec": {**base, "cuts": [{"start": 0, "end": 2, "camera": 0, "fx": [], "ops": []}]}}), "o.mp4")
s = seen("o.mp4", 1); g = dict(zip(steps, [float(x.mean()) for x in s])); order = [g[k] for k in sorted(g)]
ok("HDR: brighter stays brighter", all(y > x + 1 for x, y in zip(order, order[1:])), {k: round(g[k]) for k in sorted(g)}); ok("HDR: grey, white and no colour cast", 96 < g[.38] < 122 and 216 < g[.75] < 242 and max(float(np.ptp(x)) for x in s) < 4); ok("HDR: labelled as SDR", len(labels("o.mp4")) == 1 and "bt709" in str(labels("o.mp4")), labels("o.mp4"))
sys.exit(0 if good else 1)
