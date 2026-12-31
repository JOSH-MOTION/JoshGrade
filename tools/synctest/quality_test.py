"""How much an export loses, measured where it shows: skin, hair and cloth, a dark gradient, and fast
movement. Moving pictures are made from photographs (PHOTOS = folder or files, else public ones from
scikit-image) with a camera's noise, exported by the engine with each choice of the Export window,
and compared with the original. Needs CUT_BIN; VMAF too if FFVMAF is an ffmpeg that has it.
MIN_SSIM_HIGH fails the run if High falls below it."""
import json, os, re, subprocess, sys, tempfile, time
import numpy as np
from PIL import Image
W, H, FPS, N = 1920, 1080, 25, 50
FF = os.environ.get("FF", "ffmpeg"); VM = os.environ.get("FFVMAF"); CUT = os.environ["CUT_BIN"]; d = tempfile.mkdtemp(dir=os.environ.get("TMP_BIG"))
def photos():
    p = os.environ.get("PHOTOS")
    if p: return [np.asarray(Image.open(x).convert("RGB")) for x in ([os.path.join(p, f) for f in sorted(os.listdir(p))] if os.path.isdir(p) else p.split(":"))]
    from skimage import data
    return [data.astronaut(), data.chelsea(), data.coffee()]
P = photos(); rng = np.random.default_rng(1)
def fill(a, k=1.0):
    """At least big enough to move a full picture over it."""
    s = max((W + 420) / a.shape[1], (H + 260) / a.shape[0]) * k
    return np.asarray(Image.fromarray(a).resize((round(a.shape[1] * s), round(a.shape[0] * s)), Image.LANCZOS)).astype(np.float32)
def window(a, x, y, blur=0):
    """The picture from this place, between pixels too; `blur` = moved while the shutter was open."""
    out = 0; n = max(1, int(blur // 6))
    for i in range(n):
        q = min(max(x + blur * (i / n), 0), a.shape[1] - W - 2); r = min(max(y, 0), a.shape[0] - H - 2); xi, yi = int(q), int(r); fx, fy = q - xi, r - yi; b = a[yi:yi + H + 1, xi:xi + W + 1]
        out = out + (b[:H, :W] * (1 - fx) + b[:H, 1:] * fx) * (1 - fy) + (b[1:, :W] * (1 - fx) + b[1:, 1:] * fx) * fy
    return out / n
def scenes():
    a = fill(P[0]); yield "skin, slow camera", (window(a, 200 + 60 * np.sin(i / 14), 60 + 40 * np.sin(i / 19)) for i in range(N))
    b = fill(P[1 % len(P)], 1.0); yield "hair and cloth, fast pan", (window(b, abs((i * 34) % 760 - 380), 90 + 20 * np.sin(i / 5), 17) for i in range(N))
    y, x = np.mgrid[0:H, 0:W]; g = np.exp(-(((x - 700) / 1100) ** 2 + ((y - 300) / 800) ** 2)); g = np.stack([14 + 62 * g, 18 + 48 * g, 34 + 40 * g], -1).astype(np.float32); yield "dark gradient (a wall, a stage)", (np.roll(g, i, 1) for i in range(N))
    c = fill(P[2 % len(P)]); yield "quick turn and light flashes", (window(c, 190 + 180 * np.sin(i / 2.6), 120 + 100 * np.cos(i / 3.1), 26) * (1.25 if i % 17 == 9 else 1) for i in range(N))
src = f"{d}/src.mkv"; names = []
w = subprocess.Popen([FF, "-y", "-v", "error", "-f", "rawvideo", "-pix_fmt", "rgb24", "-s", f"{W}x{H}", "-r", str(FPS), "-i", "-", "-vf", "scale=out_color_matrix=bt709:out_range=tv:flags=accurate_rnd+full_chroma_int,format=yuv420p", "-c:v", "ffv1", "-g", "1", "-color_range", "tv", "-colorspace", "bt709", "-color_trc", "bt709", "-color_primaries", "bt709", src], stdin=subprocess.PIPE)
for name, frames in scenes():
    names.append(name)
    for f in frames: w.stdin.write(np.clip(f + rng.normal(0, 1.1, (H, W, 1)) + rng.normal(0, .7, (H, W, 3)), 0, 255).round().astype(np.uint8).tobytes())
w.stdin.close(); w.wait(); secs = len(names) * N / FPS
def gray(p, k, sc=1): return np.frombuffer(subprocess.check_output([FF, "-v", "error", "-ss", f"{k / FPS:.3f}", "-i", p, "-frames:v", "1", "-vf", "scale=in_color_matrix=bt709:in_range=tv:flags=accurate_rnd+full_chroma_int,format=rgb24", "-f", "rawvideo", "-"]), np.uint8).reshape(H, W, 3).astype(float)
def skin(a):
    """Points with the hue of skin, whatever its depth."""
    r, g, b = a[..., 0], a[..., 1], a[..., 2]; return (r > 45) & (r > g * 1.12) & (g > b * 1.02) & (r < 245) & (r - b < 130)
def steps(a):
    """How coarse a gradient is: the widest flat stretch, after the noise is averaged out."""
    m = a[:, 700:760].mean(1).mean(1) if a.ndim == 3 else a; m = np.convolve(m, np.ones(5) / 5, "valid"); q = np.round(m * 4) / 4; run = best = 1
    for i in range(1, len(q)): run = run + 1 if q[i] == q[i - 1] else 1; best = max(best, run)
    return best
j = f"{d}/a.json"; json.dump({"paths": [src]}, open(j, "w")); scene = json.loads(subprocess.check_output([CUT, "json", "videos", j]))
picks = {"High, fast": {}, "High, best picture": {"chip": False}, "Medium": {"quality": "medium"}, "Small file": {"quality": "small"}, "6 Mbps": {"mbps": 6}, "H.265 High": {"format": "hevc"}, "H.265 Medium": {"format": "hevc", "quality": "medium"}, "H.265 High, best": {"format": "hevc", "chip": False}, "ProRes 422": {"format": "prores"}}
only = os.environ.get("ONLY"); picks = {k: v for k, v in picks.items() if not only or re.search(only, k)}; bad = []
a0 = {k: gray(src, k * N + 20) for k in range(len(names))}; print(f"{'':22}{'encoder':22}{'Mbps':>6}{'x real':>8} | " + " | ".join(f"{n[:27]:27}" for n in names))
for n, dl in picks.items():
    out = f"{d}/o.{'mov' if dl.get('format') == 'prores' else 'mp4'}"; json.dump({"scene": scene, "spec": {"cuts": [{"start": 0, "end": secs, "camera": 0}], "main": 0, "deliver": dl}}, open(j, "w")); t = time.time(); subprocess.run([CUT, "json", "render", j, out], check=True); t = time.time() - t
    raw = open(out, "rb").read(1 << 20); soft = b"x264 - core" in raw or b"x265" in raw; tag = "processor" if soft else "ProRes" if dl.get("format") == "prores" else "video chip"
    f = f"[0:v]settb=1/25,setpts=N[a];[1:v]settb=1/25,setpts=N[b];[a][b]"; r = subprocess.run([FF, "-v", "error", "-i", out, "-i", src, "-lavfi", f + "ssim=stats_file=-", "-f", "null", "-"], capture_output=True, text=True).stdout; s = [float(x) for x in re.findall(r" Y:([\d.]+)", r)]
    v = []
    if VM: subprocess.run([VM, "-v", "error", "-i", out, "-i", src, "-lavfi", f + f"libvmaf=log_fmt=json:log_path={d}/v.json:n_threads=4", "-f", "null", "-"], check=True, capture_output=True); v = [x["metrics"]["vmaf"] for x in json.load(open(f"{d}/v.json"))["frames"]]
    cells = []
    for k, m in enumerate(names):
        q = s[k * N:(k + 1) * N]; e = f"{np.mean(q):.4f}" + (f" vmaf {np.mean(v[k * N:(k + 1) * N]):5.1f}" if v else "")
        if k == 0: g = gray(out, 20); z = skin(a0[0]); e += f" skin {np.abs(g[z].mean(0) - a0[0][z].mean(0)).max():.2f}"
        if k == 2: g = gray(out, 2 * N + 20); e += f" step {steps(g)}/{steps(a0[2])}"
        cells.append(f"{e:27}")
        if n.startswith(("High", "H.265 High", "ProRes")) and os.environ.get("MIN_SSIM_HIGH") and np.mean(q) < float(os.environ["MIN_SSIM_HIGH"]): bad.append((n, m, round(float(np.mean(q)), 4)))
    print(f"{n:22}{tag:22}{os.path.getsize(out) * 8 / secs / 1e6:6.1f}{secs / t:8.2f} | " + " | ".join(cells), flush=True)
print("PASS" if not bad else f"FAIL {bad}"); sys.exit(1 if bad else 0)
