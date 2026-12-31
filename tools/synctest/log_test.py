"""Log footage through the whole export: one scene is written the way each camera would (its curve,
its colour space, its code numbers, 10-bit or 8-bit, both ranges) with the independent
colour-science library, exported by the engine, and compared with the scene itself.
Needs CUT_BIN and `pip install colour-science`. SCENE = a .npy of linear BT.709 light (18% grey = 0.18)."""
import json, os, subprocess, sys, tempfile, warnings
import numpy as np
warnings.filterwarnings("ignore"); import colour; import colour.models.rgb.transfer_functions as T
W, H = 640, 360
def chart():
    """Greys from black to four times white, skin tones, and the colours of a colour chart."""
    c = [[v] * 3 for v in (0, .01, .02, .05, .1, .18, .36, .6, .9, 1.6, 2.5, 4)]
    c += [[.42, .25, .18], [.30, .16, .10], [.12, .055, .032], [.60, .42, .33], [.055, .028, .018], [.21, .105, .06]]
    c += [[.10, .16, .30], [.09, .12, .04], [.22, .20, .40], [.13, .48, .38], [.70, .20, .03], [.06, .10, .35], [.50, .08, .11], [.09, .04, .12], [.35, .48, .05], [.75, .36, .03], [.03, .04, .24], [.06, .28, .07]]
    a = np.zeros((H, W, 3)); n = 6; w = W // n; h = H // 5
    for i, v in enumerate(c): a[i // n * h:(i // n + 1) * h, i % n * w:(i % n + 1) * w] = v
    return a
lin = np.load(os.environ["SCENE"])[:H, :W] if os.environ.get("SCENE") else chart()
def screen(l, peak):
    """What the README promises: grey stays grey, white near white, brighter folded in."""
    y = l @ [.2126, .7152, .0722]; l = l * np.maximum(y, 1e-6)[..., None] ** .2; top = l.max(-1); knee = .55
    u, m = (top - knee) / (1 - knee), (peak - knee) / (1 - knee); to = np.where(top <= knee, top, np.minimum(1, knee + (1 - knee) * u * (1 + u / m ** 2) / (1 + u)))
    return np.clip(l * (to / np.maximum(top, 1e-9))[..., None], 0, 1) ** (1 / 2.4)
c, s, f, p = T.canon, T.sony, T.fujifilm_f_log, None
KINDS = {  # id: (light -> code as a part of 1023, colour space, said as a part of the range)
    "clog3-cinema": (lambda x: c.log_encoding_CanonLog3_v1_2(x, 10, True, True), "Cinema Gamut", 1), "clog-709": (lambda x: c.log_encoding_CanonLog_v1_2(x, 10, True, True), "ITU-R BT.709", 1), "clog2-cinema": (lambda x: c.log_encoding_CanonLog2_v1_2(x, 10, True, True), "Cinema Gamut", 1), "clog3-2020": (lambda x: c.log_encoding_CanonLog3_v1_2(x, 10, True, True), "ITU-R BT.2020", 1),
    "slog3-cine": (lambda x: s.log_encoding_SLog3(x, 10, True, True), "S-Gamut3.Cine", 0), "slog3-sgamut3": (lambda x: s.log_encoding_SLog3(x, 10, True, True), "S-Gamut3", 0), "slog2": (lambda x: s.log_encoding_SLog2(x, 10, True, True), "S-Gamut", 0),
    "vlog": (lambda x: T.panasonic_v_log.log_encoding_VLog(x, 10, True, True), "V-Gamut", 0), "flog": (lambda x: f.log_encoding_FLog(x, 10, True, True), "F-Gamut", 0), "flog2": (lambda x: f.log_encoding_FLog2(x, 10, True, True), "F-Gamut", 0), "nlog": (lambda x: T.nikon_n_log.log_encoding_NLog(x, 10, True, True), "N-Gamut", 0), "dlog": (lambda x: T.dji_d_log.log_encoding_DJIDLog(x), "DJI D-Gamut", 0),
    "applelog": (lambda x: (64 + 876 * T.apple_log_profile.log_encoding_AppleLogProfile(x)) / 1023, "ITU-R BT.2020", 1),
}
def code(kind):
    enc, space, legal = KINDS[kind]; m = colour.matrix_RGB_to_RGB(colour.RGB_COLOURSPACES["ITU-R BT.709"], colour.RGB_COLOURSPACES[space], None)
    return np.asarray(enc(lin @ np.asarray(m).T)), legal
def film(kind, path, full, bits, rgb2yuv="bt709"):
    y709 = {"bt709": (.2126, .0722), "bt2020nc": (.2627, .0593)}[rgb2yuv]; kr, kb = y709; e, legal = code(kind)
    # by code: these numbers stand in the file whatever its range; as a part of the range: black is 0 in a full one
    if legal and full: e = (e * 1023 - 64) / 876; Y0, Ys, Cs = 0, 1023, 1023
    elif full: Y0, Ys, Cs = 0, 1023, 1023
    else: e = (e * 1023 - 64) / 876; Y0, Ys, Cs = 64, 876, 896
    y = e @ [kr, 1 - kr - kb, kb]; cb = (e[..., 2] - y) / (2 * (1 - kb)); cr = (e[..., 0] - y) / (2 * (1 - kr)); k = 1 if bits == 10 else 1 / 4
    if full and bits == 8: Ys = Cs = 1020; k = 1 / 4
    planes = [np.clip(np.round((Y0 + Ys * y) * k), 0, 1023 if bits == 10 else 255)] + [np.clip(np.round((512 + Cs * x) * k), 0, 1023 if bits == 10 else 255) for x in (cb, cr)]
    raw = b"".join(q.astype("<u2" if bits == 10 else "u1").tobytes() for q in planes); open(path + ".raw", "wb").write(raw)
    subprocess.run(["ffmpeg", "-y", "-v", "error", "-f", "rawvideo", "-pix_fmt", "yuv444p10le" if bits == 10 else "yuv444p", "-s", f"{W}x{H}", "-r", "25", "-stream_loop", "24", "-color_range", "pc" if full else "tv", "-colorspace", rgb2yuv, "-i", path + ".raw", "-c:v", "ffv1", "-color_range", "pc" if full else "tv", "-colorspace", rgb2yuv, "-color_trc", "bt709", "-color_primaries", "bt709", path], check=True); os.remove(path + ".raw")
def look(path, t=.4):
    return np.frombuffer(subprocess.check_output(["ffmpeg", "-v", "error", "-ss", str(t), "-i", path, "-frames:v", "1", "-vf", f"scale={W}:{H}:in_color_matrix=bt709:in_range=tv:flags=bicubic+accurate_rnd+full_chroma_int,format=rgb24", "-f", "rawvideo", "-"]), np.uint8).reshape(H, W, 3) / 255
CUT = os.environ["CUT_BIN"]; bad = []; d = tempfile.mkdtemp()
def export(src, kind, out):
    j = f"{d}/a.json"; json.dump({"paths": [src]}, open(j, "w")); sc = json.loads(subprocess.check_output([CUT, "json", "videos", j])); json.dump({"scene": sc, "log": {src: kind}, "spec": {"cuts": [{"start": 0, "end": 1, "camera": 0}], "main": 0, "deliver": {"short": H, "chip": False}}}, open(j, "w")); subprocess.run([CUT, "json", "render", j, out], check=True)
def lab(a): return colour.XYZ_to_Lab(colour.RGB_to_XYZ(a, "ITU-R BT.709", cctf_decoding=lambda v: v ** 2.4))
flat = not os.environ.get("SCENE")
for kind in KINDS:
    top = {True: KINDS[kind][2] and 940 / 1023 or 1, False: 1}
    for full, bits, m in ((True, 10, "bt709"), (False, 10, "bt709"), (True, 8, "bt709"), (False, 10, "bt2020nc")):
        src, out = f"{d}/{kind}-{full}-{bits}-{m}.mkv", f"{d}/o.mp4"; film(kind, src, full, bits, m); export(src, kind, out)
        dec = {"clog3-cinema": c.log_decoding_CanonLog3_v1_2, "clog3-2020": c.log_decoding_CanonLog3_v1_2, "clog-709": c.log_decoding_CanonLog_v1_2, "clog2-cinema": c.log_decoding_CanonLog2_v1_2, "slog3-cine": s.log_decoding_SLog3, "slog3-sgamut3": s.log_decoding_SLog3, "slog2": s.log_decoding_SLog2, "vlog": T.panasonic_v_log.log_decoding_VLog, "flog": f.log_decoding_FLog, "flog2": f.log_decoding_FLog2, "nlog": T.nikon_n_log.log_decoding_NLog}.get(kind)
        peak = float(dec(np.float64(top[full]), 10, True, True)) if dec else float(T.dji_d_log.log_decoding_DJIDLog(1.) if kind == "dlog" else T.apple_log_profile.log_decoding_AppleLogProfile((top[full] * 1023 - 64) / 876))
        # what the camera itself can't hold is as bright as it goes
        want = screen(np.minimum(lin, peak), max(peak, 1.5) ** 1.2); got = look(out); e = np.sqrt(((lab(want) - lab(got)) ** 2).sum(-1))
        if flat: e = np.array([[e[y * H // 5 + 20:(y + 1) * H // 5 - 20, x * (W // 6) + 20:(x + 1) * (W // 6) - 20].mean() for x in range(6)] for y in range(5)])
        if os.environ.get("WORST") and flat: i = int(e.argmax()); y, x = divmod(i, 6); q = (y * H // 5 + 36, x * (W // 6) + 53); print("   worst patch", i, "scene", lin[q], "want", (want[q] * 255).round(1), "got", (got[q] * 255).round(1), "error", e.max().round(1))
        print(f"{kind:14} {'full ' if full else 'video'} {bits:2}-bit {m:8} colour error: mean {e.mean():.2f}, 99% below {np.percentile(e, 99):.2f}")
        dark = 0
        if flat: dark = got[36, 53].max() * 255; e = e.reshape(-1)[1:]  # black by itself: a step or two of 255
        if e.mean() > (1.2 if flat else 1.6) or np.percentile(e, 99) > (3 if bits == 10 else 4) + (0 if flat else 2) or dark > 2.5: bad.append((kind, full, bits, m))
        if os.environ.get("OUT") and bits == 10 and full and m == "bt709":
            from PIL import Image
            raw = np.clip(code(kind)[0], 0, 1); Image.fromarray((np.hstack([raw, got, want]) * 255).round().astype(np.uint8)).save(f"{os.environ['OUT']}/log_{kind}.png")
print("PASS" if not bad else f"FAIL {bad}"); sys.exit(1 if bad else 0)
