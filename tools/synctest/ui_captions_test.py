"""Every caption design over a playing video, in the engine the Mac app uses (WebKit) and in
Chromium (Windows): are the words really on the picture whenever someone is speaking?
Env: ENGINE=webkit|chromium, CLIP=a talk (mp4), WORDS=its words.json, TRAILER_BIN."""
import os, sys, json, time, io, subprocess, shutil
ENGINE = os.environ.get("ENGINE", "webkit"); CLIP = os.environ["CLIP"]; WORDS = os.environ["WORDS"]
import tempfile; V = tempfile.mkdtemp(); os.environ["VTEST"] = V
d = json.load(open(WORDS)); d = d["words"] if isinstance(d, dict) else d; json.dump(d, open(V + "/words.json", "w"))
shutil.copy(CLIP, V + "/sermon.mp4")
if ENGINE == "chromium": subprocess.run(["ffmpeg", "-y", "-loglevel", "error", "-i", CLIP, "-vf", "scale=960:-2", "-c:v", "libvpx", "-deadline", "realtime", "-cpu-used", "8", "-b:v", "2M", "-g", "12", "-c:a", "libopus", V + "/sermon.webm"], check=True)
else: open(V + "/sermon.webm", "w").close()
src = open(os.path.join(os.path.dirname(os.path.abspath(__file__)), "ui_trailer_test.py")).read()
exec(src[:src.index("with sync_playwright()")])
if ENGINE == "webkit": MOCK = MOCK.replace(".replace('sermon.mp4','sermon.webm')", "")
import numpy as np
from PIL import Image
OUT = os.environ.get("OUT", V)
grab = lambda pg: np.asarray(Image.open(io.BytesIO(pg.locator(".player").screenshot())).convert("RGB")).astype(int)
with sync_playwright() as p:
    b = getattr(p, ENGINE).launch(); pg = b.new_page(viewport={"width": 1320, "height": 840})
    errs = []; pg.on("pageerror", lambda e: errs.append(str(e)))
    pg.expose_function("engine", engine); pg.add_init_script(MOCK); pg.goto(os.environ.get("APP", "http://localhost:4173/")); time.sleep(1.5)
    pg.get_by_role("button", name="Video", exact=True).or_(pg.get_by_role("tab", name="Video", exact=True)).or_(pg.get_by_role("radio", name="Video", exact=True)).first.click()
    pg.get_by_role("tab", name="Auto captions").click(); time.sleep(.5)
    pg.locator("button:visible", has_text=re.compile("Add|Choose")).first.click(); time.sleep(1.5)
    pg.get_by_role("button", name="Generate captions").first.click(); pg.wait_for_selector(".cue-time", timeout=20000); time.sleep(1)
    names = [t["name"] for t in json.loads(run("templates"))]
    pg.evaluate("document.querySelector('.player video').muted=true")
    has = "!!document.querySelector('.cap-frame .kinetic text, .cap-frame .tpl-anim')"
    def shown(pg):  # words that are really on the picture: with them and without
        a = grab(pg); pg.add_style_tag(content=".cap-frame{visibility:hidden!important}"); time.sleep(.12); c = grab(pg)
        pg.evaluate("document.head.lastElementChild.remove()"); return int((abs(a - c).max(2) > 40).sum())
    seek = lambda t: (pg.evaluate("(t)=>{const v=document.querySelector('.player video');v.pause();v.currentTime=t}", t), time.sleep(.7))
    for k, n in enumerate(names):
        if os.environ.get("ONLY") and os.environ["ONLY"] not in n: continue
        seek(0); pg.locator(".tpl-tile").filter(has=pg.locator(f'.tpl-name:text-is("{n}")')).first.click(); time.sleep(.9)
        first = shown(pg)  # picked while the video stands at the very start
        still = []
        for t in (4.4, 13.0, 1e9): seek(t if t < 1e8 else words[-1]["end"] + 3); still.append(shown(pg))
        # play: is there ever a moment of speech without words?
        log = pg.evaluate("""(has)=>new Promise(r=>{const v=document.querySelector('.player video');v.currentTime=0;const o=[];v.play().catch(()=>{});const t0=performance.now();
          const f=()=>{o.push([v.currentTime,eval(has)]);performance.now()-t0<%d?requestAnimationFrame(f):(v.pause(),r(o))};requestAnimationFrame(f)})""" % (float(os.environ.get("SECS", "8")) * 1000), has)
        speech = [x for x in log if any(w["start"] + .15 < x[0] < w["end"] for w in words)]; miss = [round(x[0], 2) for x in speech if not x[1]]
        ok(n, min([first, *still]) > 120 and len(speech) > 20 and len(miss) <= max(1, len(speech) * .01), f"picked at the start {first} px, stills {still}, playing {len(speech)} looks, {len(miss)} without words {miss[:5]}"); sys.stdout.flush()
    pg.screenshot(path=f"{OUT}/cap_page.png"); print(errs[:3]); b.close()
sys.exit(0 if all(checks) and not errs else 1)
