#!/usr/bin/env python3
"""Simulate a real multi-camera shoot for testing JoshGrade's sync, with ground truth.

An "event" (talk / ceremony / interview) happens in one room: a host speaking, other people
talking, music, crowd noise, applause. It is heard by:
  - a recorder with a lav mic on the host (split into several files, with a stop in between),
  - camera A near the stage, camera B at the back (reverb, crowd), sometimes a phone (C),
each with its own clock rate (drift), mic colour, auto gain, noise, handling bumps, AAC.
Cameras record many takes that start and stop at different times. Some clips are from a
different event altogether (must NOT be synced) and some hold only a song that is played twice.

Usage: sim_event.py OUTDIR --seed N [--minutes M] [--no-recorder] [--cams AB|ABC] [--hard]
Writes OUTDIR/truth.json: for each file its world start time and clock rate.
"""
import argparse, glob, json, os, random, subprocess, sys
import numpy as np
import soundfile as sf
from scipy.signal import fftconvolve, lfilter, butter, sosfilt

SR = 16000
HERE = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
AUDIO = os.path.join(os.path.dirname(HERE), "testaudio")


def load_speakers():
    spk = {}
    for f in sorted(glob.glob(os.path.join(AUDIO, "LibriSpeech/dev-clean/*/*/*.flac"))):
        s = f.split(os.sep)[-3]
        spk.setdefault(s, []).append(f)
    return spk


def load_music():
    out = []
    for f in sorted(glob.glob(os.path.join(AUDIO, "librosa-data/audio/*.ogg"))):
        if ".hq." in f:
            continue
        name = os.path.basename(f)
        if any(k in name for k in ["198-209", "3436-", "5703-", "robin", "bird"]):
            continue  # speech / birds
        x, sr = sf.read(f, dtype="float32", always_2d=True)
        x = x.mean(1)
        x = np.interp(np.arange(0, len(x) * SR / sr) * sr / SR, np.arange(len(x)), x).astype(np.float32)
        out.append(x / (np.abs(x).max() + 1e-9))
    return out


def read16(f):
    x, sr = sf.read(f, dtype="float32")
    assert sr == SR
    return x


USED = set()


def fresh(files, rng):
    """An utterance nobody has said yet in this event (real speech never repeats exactly)."""
    pool = [f for f in files if f not in USED]
    if not pool:
        pool = [f for f in ALL_FILES if f not in USED]
    if pool:
        f = rng.choice(pool)
        USED.add(f)
        return read16(f)
    # out of material: reuse with a different pitch/speed, which changes every detail
    x = read16(rng.choice(files))
    k = rng.uniform(0.85, 1.15)
    return np.interp(np.arange(0, len(x) - 1, k), np.arange(len(x)), x).astype(np.float32)


def speech_track(files, T, rng, busy=0.75, quiet_spans=()):
    """A person talking on and off over T seconds."""
    y = np.zeros(int(T * SR), np.float32)
    t = rng.uniform(0, 3)
    while t < T:
        if any(a <= t < b for a, b in quiet_spans):
            t = next(b for a, b in quiet_spans if a <= t < b) + rng.uniform(0.5, 3)
            continue
        x = fresh(files, rng)
        x = x / (np.sqrt(np.mean(x * x)) + 1e-9) * 0.1
        i = int(t * SR)
        j = min(len(y), i + len(x))
        y[i:j] += x[: j - i] * rng.uniform(0.7, 1.3)
        t += len(x) / SR + (rng.uniform(0.2, 1.5) if rng.random() < busy else rng.uniform(3, 20))
    return y


def babble(spk, T, rng, n=8):
    keys = list(spk.keys())
    y = np.zeros(int(T * SR), np.float32)
    for k in rng.sample(keys, n):
        y += speech_track(spk[k], T, rng, busy=0.9) * rng.uniform(0.5, 1.0)
    sos = butter(2, 2500, "low", fs=SR, output="sos")
    return sosfilt(sos, y).astype(np.float32) / np.sqrt(n)


def applause(T, rng, times):
    y = np.zeros(int(T * SR), np.float32)
    for t in times:
        d = rng.uniform(3, 9)
        n = int(d * SR)
        env = np.minimum(1, np.linspace(0, 6, n)) * np.exp(-np.linspace(0, 3, n))
        # many individual claps = dense impulses
        noise = np.random.default_rng(rng.randint(0, 1 << 30)).standard_normal(n).astype(np.float32)
        claps = (np.random.default_rng(rng.randint(0, 1 << 30)).random(n) < 0.004).astype(np.float32)
        x = lfilter([1], [1, -0.9], claps * noise).astype(np.float32) * env * 0.5
        i = int(t * SR)
        j = min(len(y), i + n)
        y[i:j] += x[: j - i]
    return y


def rir(rt60, rng, direct=1.0):
    n = int(rt60 * SR)
    t = np.arange(n) / SR
    g = np.random.default_rng(rng.randint(0, 1 << 30))
    h = g.standard_normal(n).astype(np.float32) * np.exp(-6.9 * t / rt60).astype(np.float32) * 0.12
    h[:int(0.003 * SR)] = 0
    h[0] = direct
    # a few early reflections
    for _ in range(6):
        k = g.integers(int(0.004 * SR), int(0.03 * SR))
        h[k] += g.uniform(-0.5, 0.5)
    return h / np.sqrt(np.sum(h * h))


def delay(x, secs):
    k = int(round(secs * SR))
    return np.concatenate([np.zeros(k, np.float32), x[: len(x) - k]]) if k > 0 else x


def agc(x, target=0.15, speed=0.3):
    env = lfilter([1 - np.exp(-1 / (speed * SR))], [1, -np.exp(-1 / (speed * SR))], np.abs(x))
    g = np.clip(target / np.maximum(env, 1e-3), 0.3, 12)
    return (x * g).astype(np.float32)


def mic(sources, gains, rt60, dly, rng, noise_db=-55, hp=100, use_agc=True, bumps=0, T=0):
    y = np.zeros_like(sources[0])
    for s, g in zip(sources, gains):
        if g:
            y += s * g
    if rt60 > 0:
        y = fftconvolve(y, rir(rt60, rng), mode="full")[: len(y)].astype(np.float32)
    y = delay(y, dly)
    g = np.random.default_rng(rng.randint(0, 1 << 30))
    y += g.standard_normal(len(y)).astype(np.float32) * 10 ** (noise_db / 20)
    # handling bumps / wind (only this mic hears them)
    for _ in range(bumps):
        t = rng.uniform(0, T - 1)
        n = int(rng.uniform(0.05, 0.6) * SR)
        i = int(t * SR)
        b = lfilter([1], [1, -0.995], g.standard_normal(n).astype(np.float32)) * 0.02 * rng.uniform(0.3, 2)
        y[i:i + n] += b[: len(y[i:i + n])]
    if hp:
        y = sosfilt(butter(2, hp, "high", fs=SR, output="sos"), y).astype(np.float32)
    if use_agc:
        y = agc(y)
    return np.clip(y, -1, 1).astype(np.float32)  # loud parts clip


def take(track, t0, dur, ppm):
    """Samples a device with clock error `ppm` records from world time t0 for `dur` of its own seconds."""
    n = int(dur * SR)
    tw = t0 + np.arange(n) / SR * (1 + ppm * 1e-6)
    idx = tw * SR
    ok = (idx >= 0) & (idx < len(track) - 1)
    out = np.zeros(n, np.float32)
    out[ok] = np.interp(idx[ok], np.arange(len(track)), track).astype(np.float32)
    return out


def takes(T, rng, mean_len, gap, short_frac=0.15, start=None):
    out = []
    t = rng.uniform(0, 40) if start is None else start
    while t < T - 5:
        if rng.random() < short_frac:
            d = rng.uniform(4, 12)  # b-roll
        else:
            d = min(rng.expovariate(1 / mean_len) + 15, 900)
        d = min(d, T - t)
        if d >= 3:
            out.append((t, d))
        t += d + rng.uniform(*gap)
    return out


NO_CLOCK = False


def encode(path, x, sr_out, video, ctime, stereo=True):
    tmp = path + ".tmp.wav"
    sf.write(tmp, x, SR, subtype="FLOAT")
    dur = len(x) / SR
    ch = "2" if stereo else "1"
    if video:
        w, h, fps = video
        cmd = ["ffmpeg", "-v", "error", "-y", "-f", "lavfi", "-i", f"color=c=gray:s={w}x{h}:r={fps}:d={dur:.3f}", "-i", tmp,
               "-map", "0:v", "-map", "1:a", "-c:v", "libx264", "-preset", "ultrafast", "-tune", "stillimage", "-crf", "40",
               "-c:a", "aac", "-b:a", "128k", "-ar", str(sr_out), "-ac", ch, "-shortest",
               *([] if NO_CLOCK else ["-metadata", f"creation_time={ctime}"]), path]
    else:
        cmd = ["ffmpeg", "-v", "error", "-y", "-i", tmp, "-ar", str(sr_out), "-ac", ch, "-c:a", "pcm_s24le",
               "-metadata", f"creation_time={ctime}", path]
    subprocess.run(cmd, check=True)
    os.remove(tmp)


def iso(epoch):
    import datetime
    return datetime.datetime.fromtimestamp(epoch, datetime.timezone.utc).strftime("%Y-%m-%dT%H:%M:%S.000000Z")


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("out")
    ap.add_argument("--seed", type=int, default=1)
    ap.add_argument("--minutes", type=float, default=20)
    ap.add_argument("--no-recorder", action="store_true")
    ap.add_argument("--cams", default="AB")
    ap.add_argument("--hard", action="store_true", help="far camera, loud crowd, more b-roll")
    ap.add_argument("--no-clock", action="store_true", help="files carry no recording time (exports, WhatsApp)")
    a = ap.parse_args()
    global NO_CLOCK
    NO_CLOCK = a.no_clock
    rng = random.Random(a.seed)
    os.makedirs(a.out, exist_ok=True)
    T = a.minutes * 60
    spk = load_speakers()
    global ALL_FILES
    ALL_FILES = sorted(f for v in spk.values() for f in v)
    keys = sorted(spk)
    rng.shuffle(keys)
    music = load_music()

    # --- the event
    nsongs = max(2, int(T / 400))
    song_spans = []
    t = rng.uniform(60, 200)
    repeated = rng.randrange(len(music))
    song_ids = []
    for k in range(nsongs):
        sid = repeated if k in (0, nsongs - 1) else rng.randrange(len(music))  # first and last song are the same track
        L = min(len(music[sid]) / SR, rng.uniform(40, 120))
        if t + L > T - 10:
            break
        song_spans.append((t, t + L, sid))
        t += L + rng.uniform(120, 400)
    mus = np.zeros(int(T * SR), np.float32)
    for (s, e, sid) in song_spans:
        n = int((e - s) * SR)
        x = music[sid][:n]
        i = int(s * SR)
        mus[i:i + len(x)] += x * 0.25
    quiet = [(s, e) for s, e, _ in song_spans]
    host = speech_track(spk[keys[0]] + spk[keys[-3]] + spk[keys[-4]], T, rng, busy=0.85, quiet_spans=quiet)
    guests = speech_track(spk[keys[1]], T, rng, busy=0.3, quiet_spans=quiet) * 0.8 + speech_track(spk[keys[2]], T, rng, busy=0.2, quiet_spans=quiet) * 0.7
    crowd = babble({k: spk[k] for k in keys[3:]}, T, rng, n=6) * (0.6 if a.hard else 0.35)
    claps = applause(T, rng, [e + 0.5 for s, e, _ in song_spans] + [rng.uniform(0, T) for _ in range(int(T / 300))])
    src = [host, guests, crowd, mus, claps]

    epoch0 = 1766300000.0  # world time 0
    truth = {"T": T, "files": {}}

    # --- recorder: lav on the host, split into files with a stop in between
    if not a.no_recorder:
        rec = mic(src, [1.0, 0.12, 0.05, 0.08, 0.05], 0.15, 0.0, rng, noise_db=-65, hp=80, use_agc=False)
        ppm = 0.0
        t = 0.0
        files = []
        cut = rng.uniform(0.35, 0.65) * T
        files.append((rng.uniform(0, 20), cut))
        files.append((cut + rng.uniform(30, 120), T))
        rclock = rng.uniform(-300, 300)  # recorder's clock is wrong by minutes
        for i, (s, e) in enumerate(files):
            name = f"ZOOM{i + 1:04d}.WAV"
            x = take(rec, s, e - s, ppm)
            encode(os.path.join(a.out, name), x, 48000, None, iso(epoch0 + s + rclock), stereo=False)
            truth["files"][name] = {"start": s, "dur": e - s, "ppm": ppm, "kind": "recorder"}

    # --- cameras
    cams = {
        "A": dict(gains=[0.5, 0.35, 0.25, 0.5, 0.4], rt60=0.35, dly=0.004, noise=-52, video=(160, 90, 25), sr=48000, mean=150, gap=(2, 45), prefix="A001C", ppm=rng.uniform(-25, 25), bumps=6),
        "B": dict(gains=[0.25, 0.25, 0.55, 0.6, 0.6], rt60=0.9 if a.hard else 0.6, dly=0.012, noise=-48, video=(192, 108, 29.97), sr=48000, mean=200, gap=(1, 60), prefix="C", ppm=rng.uniform(-25, 25), bumps=10),
        "C": dict(gains=[0.3, 0.3, 0.5, 0.5, 0.5], rt60=0.5, dly=0.008, noise=-45, video=(144, 256, 30), sr=44100, mean=40, gap=(20, 180), prefix="IMG_", ppm=rng.uniform(-40, 40), bumps=4),
    }
    for cam in a.cams:
        c = cams[cam]
        hear = mic(src, c["gains"], c["rt60"], c["dly"], rng, noise_db=c["noise"], bumps=c["bumps"] * int(T / 300), T=T)
        tk = takes(T, rng, c["mean"], c["gap"], short_frac=0.3 if a.hard else 0.15)
        cclock = rng.uniform(-900, 900)
        d = os.path.join(a.out, f"cam{cam}")
        os.makedirs(d, exist_ok=True)
        for i, (s, dur) in enumerate(tk):
            num = 1 + i
            name = f"{c['prefix']}{num:04d}.MP4" if cam != "C" else f"IMG_{4000 + num}.MOV"
            x = take(hear, s, dur, c["ppm"])
            encode(os.path.join(d, name), np.stack([x, x * 0.97], 1), c["sr"], c["video"], iso(epoch0 + s + cclock))
            truth["files"][f"cam{cam}/{name}"] = {"start": s, "dur": dur, "ppm": c["ppm"], "kind": "camera", "cam": cam}

    # --- clips from somewhere else (must stay unsynced)
    other_rng = random.Random(a.seed + 999)
    for i in range(2):
        cam = a.cams[0]
        c = cams[cam]
        dur = other_rng.uniform(20, 90)
        o_src = [speech_track(spk[keys[-1 - i]], dur + 1, other_rng), babble({k: spk[k] for k in keys[5:12]}, dur + 1, other_rng, 4) * 0.4]
        x = mic(o_src + [np.zeros_like(o_src[0])] * 3, c["gains"], c["rt60"], 0, other_rng, noise_db=c["noise"])
        name = f"{c['prefix']}{900 + i:04d}.MP4"
        encode(os.path.join(a.out, f"cam{cam}", name), np.stack([x[: int(dur * SR)]] * 2, 1), c["sr"], c["video"], iso(epoch0 - 86400 * 3 + i * 100))
        truth["files"][f"cam{cam}/{name}"] = {"start": None, "dur": dur, "ppm": 0, "kind": "elsewhere", "cam": cam}

    truth["songs"] = [(s, e, sid) for s, e, sid in song_spans]
    truth["repeated_song"] = repeated
    with open(os.path.join(a.out, "truth.json"), "w") as f:
        json.dump(truth, f, indent=1)
    n = len(truth["files"])
    print(f"{a.out}: {n} files, {T / 60:.0f} min, songs {[(round(s), round(e), sid) for s, e, sid in song_spans]}")


if __name__ == "__main__":
    main()
