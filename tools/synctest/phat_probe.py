import json, subprocess, sys, numpy as np
d, a, b = sys.argv[1:4]
T = json.load(open(d + "/truth.json"))["files"]
def rd(f):
    x = subprocess.run(["ffmpeg", "-v", "error", "-i", f"{d}/{f}", "-ac", "1", "-ar", "8000", "-f", "f32le", "-"], capture_output=True).stdout
    return np.frombuffer(x, np.float32)
xa, xb = rd(a), rd(b)
off = T[b]["start"] - T[a]["start"]
print("true offset", off, "ov", min(len(xa)/8000 - off, len(xb)/8000) - max(0, -off))
def phat(hay, nd, sr=8000, lo=150, hi=3200, wpow=1.0):
    n = 1 << int(np.ceil(np.log2(len(hay) + len(nd))))
    H = np.fft.rfft(hay, n); N = np.fft.rfft(nd, n)
    X = H * np.conj(N); f = np.fft.rfftfreq(n, 1/sr)
    m = np.abs(X); X = np.where((f >= lo) & (f <= hi) & (m > 1e-12), X / np.maximum(m, 1e-12) ** wpow, 0)
    c = np.fft.irfft(X, n)[: len(hay) - len(nd) + 1]
    k = np.argmax(c); return k, c[k] / np.mean(np.abs(c))
M = 0.12
t0 = max(0, -off) + 1
for W in [3, 5, 10, 20, 40]:
    res = []
    for t in np.arange(t0, t0 + 200, W):
        nd = xb[int(t*8000): int((t+W)*8000)]
        s = int((t + off - M) * 8000)
        if s < 0 or len(nd) < W*8000 or s + len(nd) + 2*M*8000 > len(xa): continue
        hay = xa[s: s + len(nd) + int(2*M*8000)]
        for wp in [1.0, 0.7]:
            k, sh = phat(hay, nd, wpow=wp)
            res.append((wp, round((k/8000 - M)*1000, 1), round(sh, 1)))
    print(W, "s:", [r for r in res if r[0] == 1.0][:6], " beta.7:", [r[1:] for r in res if r[0] == 0.7][:6])
