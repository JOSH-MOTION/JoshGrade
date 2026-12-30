"""A clip and its words for the UI tests where no real footage can be kept (GitHub).
Usage: mk_ci_media.py DIR  ->  DIR/clip.mp4, DIR/broll.mp4, DIR/words.json"""
import json, subprocess, sys, os
D = sys.argv[1]; os.makedirs(D, exist_ok=True)
def ff(*a): subprocess.run(["ffmpeg", "-y", "-v", "error", *a], check=True)
# slow gradients with a moving box: every frame differs, and small differences in decoding stay small
box = lambda d, s: f"gradients=s=1280x720:r=25:d={d}:c0=0x305080:c1=0xC08040:c2=0x408050:n=3:speed=0.01:seed={s}[g];color=c=0xE0E0E0:s=100x100:r=25:d={d}[b];[g][b]overlay=x='mod(n*6,1180)':y=300:shortest=1,format=yuv420p[v]"
for name, d, s in (("clip", 37, 1), ("broll", 34, 7)):
    ff("-filter_complex", box(d, s) + f";sine=f=220:d={d},volume='0.4+0.4*sin(2*PI*t*1.7)':eval=frame[a]", "-map", "[v]", "-map", "[a]", "-c:v", "libx264", "-crf", "16", "-g", "25", "-c:a", "aac", "-t", str(d), f"{D}/{name}.mp4")
text = "in the beginning there was a small light and the people who saw it walked toward it together. they carried water and bread for the road. nobody asked how far it was. when the night came they sang until the morning found them. then the oldest among them said we have arrived, look at one another. and they did."
words, t = [], .3
for w in (text + " " + text).split():
    if t > 33: break
    n = .16 + .035 * len(w); words.append({"text": w, "start": round(t, 3), "end": round(t + n, 3), "prob": .95}); t += n + (.55 if w.endswith(".") else .05)
json.dump(words, open(f"{D}/words.json", "w"))
