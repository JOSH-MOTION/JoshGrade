"""Trailer tab with the real engine behind a stand-in app shell: find lines, type a line, play
with live titles, compare the live preview with the exported frame, switch to tall.
Needs: `vite preview` on 4173, the media-core `trailer` example, and VTEST with sermon.mp4 + words.json."""
import json, os, subprocess, sys, tempfile, time, http.server, threading, functools, re
from playwright.sync_api import sync_playwright
V = os.environ.get("VTEST", "/home/claude/vtest")
BIN = os.environ.get("TRAILER_BIN", "/home/claude/target/release/examples/trailer")

class H(http.server.SimpleHTTPRequestHandler):
    """Static files with byte ranges (a video player can't seek without them)."""
    def log_message(self, *a): pass
    def do_GET(self):
        p = self.translate_path(self.path)
        if not os.path.isfile(p): return self.send_error(404)
        n = os.path.getsize(p); m = re.match(r"bytes=(\d+)-(\d*)", self.headers.get("Range", ""))
        a, b = (int(m[1]), int(m[2] or n - 1)) if m else (0, n - 1)
        self.send_response(206 if m else 200); self.send_header("Content-Type", "image/jpeg" if p.endswith("jpg") else "audio/mpeg" if p.endswith("mp3") else "video/webm" if p.endswith("webm") else "video/mp4"); self.send_header("Accept-Ranges", "bytes")
        self.send_header("Access-Control-Allow-Origin", "*")
        if m: self.send_header("Content-Range", f"bytes {a}-{b}/{n}")
        self.send_header("Content-Length", str(b - a + 1)); self.end_headers()
        with open(p, "rb") as f:
            f.seek(a)
            try: self.wfile.write(f.read(b - a + 1))
            except OSError: pass
threading.Thread(target=http.server.ThreadingHTTPServer(("", 4199), functools.partial(H, directory=V)).serve_forever, daemon=True).start()

def run(*a):
    r = subprocess.run([BIN, *a], capture_output=True, text=True)
    if r.returncode: raise RuntimeError(r.stderr[-400:])
    return r.stdout
def tmp(o):
    f = tempfile.NamedTemporaryFile("w", suffix=".json", delete=False); json.dump(o, f); f.close(); return f.name
SPEC = {}
def engine(cmd, args):
    a = json.loads(args)
    if cmd == "kinetic_layout": return run("layout", tmp(a))
    if cmd == "caption_cues": return run("cues", tmp(a["words"]), a["template"], *[str(a[k]) for k in ("width", "height", "scale", "lines", "wordsAtOnce")])
    if cmd == "trailer_suggest": return run("suggest", V + "/sermon.mp4", tmp(a["words"]), str(a["seconds"]))
    if cmd in ("trailer_draft", "job_trailer"):
        SPEC[cmd] = a
        for l in a["spec"]["lines"]: l["path"] = V + "/sermon.mp4"
        out = V + "/ui_draft.mp4"; run("render", tmp({**a["spec"], "draft": True}), out)
        return json.dumps("ui_draft.mp4")
    return "null"
words = json.loads(run("spread", V + "/words.json"))
MOCK = """
let cb=0; window.__SUBS__={};
window.__TAURI_EVENT_PLUGIN_INTERNALS__={unregisterListener:()=>{}};
window.__TAURI_INTERNALS__={ transformCallback:(f)=>{const id=++cb;window['_'+id]=f;return id;}, unregisterCallback:()=>{},
 convertFileSrc:(p)=>'http://localhost:4199/'+p.split('/').pop().replace('sermon.mp4','sermon.webm').replace('ui_draft.mp4','ui_draft.webm'),
 metadata:{currentWindow:{label:'main'},currentWebview:{label:'main'}},
 invoke: async (cmd,args)=>{
  if(cmd==='media_collect') return {items:[{path:'/v/sermon.mp4',kind:'video',info:{path:'/v/sermon.mp4',duration:%f,has_video:true,has_audio:true,width:1920,height:1080,fps_num:25,fps_den:1}}],skipped:[]};
  if(cmd==='plugin:dialog|open') return args.options.directory?'/v/out':['/v/sermon.mp4'];
  if(cmd==='caption_models') return [{id:'accurate',label:'Accurate',size_mb:488,description:'',downloaded:true}];
  if(cmd==='caption_templates') return %s;
  if(cmd==='list_looks') return [{id:'natural',name:'Natural',description:''},{id:'warm',name:'Warm',description:''}];
  if(cmd==='preview_source') return {src:args.path,reason:'3840×2160 at 100 Mbit/s'};
  if(cmd==='caption_transcribe') return {language:'en',duration:48,words:%s};
  if(cmd==='trailer_focus') return args.lines.map(()=>0.72);
  if(['caption_cues','kinetic_layout','trailer_suggest','trailer_draft','job_trailer'].includes(cmd)) return JSON.parse(await window.engine(cmd,JSON.stringify(args)));
  if(cmd==='catalog_load') return null;
  if(cmd==='look_thumbs'||cmd==='jobs_list') return [];
  if(cmd&&cmd.startsWith('plugin:event')) return 1;
  return [];
 }};
""" % (words[-1]["end"] + 1, run("templates"), json.dumps(words))
if not os.path.exists(V + "/sermon.webm"):  # the test browser has no H.264
    subprocess.run(["ffmpeg", "-y", "-loglevel", "error", "-i", V + "/sermon.mp4", "-vf", "scale=960:-2", "-c:v", "libvpx", "-deadline", "realtime", "-cpu-used", "8", "-b:v", "2M", "-g", "12", "-c:a", "libopus", V + "/sermon.webm"], check=True)
checks = []
def ok(n, c, x=""):
    checks.append(bool(c)); print("PASS" if c else "FAIL", n, x)
KEEPS = """;(()=>{const t=window.__TAURI_INTERNALS__,f=t.invoke;t.kept={};t.invoke=async(c,a,...r)=>{if(c==='work_save'){t.kept[a.key]=a.json;return null}return f(c,a,...r)}})();"""
with sync_playwright() as p:
    b = p.chromium.launch(args=["--autoplay-policy=no-user-gesture-required"]); pg = b.new_page(viewport={"width": 1440, "height": 900})
    errs = []; pg.on("pageerror", lambda e: errs.append(str(e)))
    pg.expose_function("engine", engine); pg.add_init_script(MOCK + KEEPS); pg.goto("http://localhost:4173/"); time.sleep(1.5)
    pg.get_by_role("button", name="Video", exact=True).or_(pg.get_by_role("tab", name="Video", exact=True)).or_(pg.get_by_role("radio", name="Video", exact=True)).first.click()
    pg.get_by_role("tab", name="Trailer").click(); pg.screenshot(path=V + "/ui1.png")
    pg.locator(".video-app .empty-actions button").click(); time.sleep(1)
    pg.get_by_role("button", name="Find the strongest lines").click(); pg.wait_for_selector(".tr-line", timeout=20000)
    n = pg.locator(".tr-line").count(); ok("lines suggested", n >= 3, n)
    txt = " ".join(t.input_value() for t in pg.locator(".tr-body textarea").all()); ok("no housekeeping", "offering" not in txt and "page" not in txt)
    time.sleep(1.0); pg.get_by_role("button", name="Play line 3").click()
    pg.wait_for_function("document.querySelectorAll('.tr-frame .kinetic text').length>=2", timeout=15000); time.sleep(.5)
    pg.evaluate("document.querySelector('.tr-frame video').pause()"); time.sleep(.3)
    st = pg.evaluate("[document.querySelector('.tr-frame video').currentTime,[...document.querySelectorAll('.tr-frame .kinetic text')].map(t=>t.textContent)]"); ok("live titles while playing", len(st[1]) >= 2, st)
    pg.screenshot(path=V + "/ui2.png")
    box = pg.evaluate("""(()=>{const f=document.querySelector('.tr-frame').getBoundingClientRect();return [...document.querySelectorAll('.tr-frame .kinetic text')].map(t=>{const b=t.getBoundingClientRect();return [(b.left-f.left)/f.width,(b.right-f.left)/f.width]})})()""")
    lines = json.loads((time.sleep(1), pg.evaluate("window.__TAURI_INTERNALS__.kept.trailer"))[1])["lines"]; ok("trailer is remembered", len(lines) == n)
    # the exported frame at the same moment: the words must sit in the same place
    from PIL import Image; import numpy as np
    spec = dict(lines=[{**{k: lines[2][k] for k in ("start", "end", "text", "words")}, "path": V + "/black.mp4"}], style="sermon-impact", scale=1, position="lower", darken=0)
    subprocess.run(["ffmpeg", "-y", "-loglevel", "error", "-f", "lavfi", "-i", f"color=black:s=1920x1080:r=25:d={words[-1]['end']+1}", "-c:v", "libx264", "-preset", "ultrafast", V + "/black.mp4"], check=True)
    run("render", tmp(spec), V + "/cmp.mp4"); at = st[0] - max(0, lines[2]["start"] - .12)
    subprocess.run(["ffmpeg", "-y", "-loglevel", "error", "-ss", f"{at:.3f}", "-i", V + "/cmp.mp4", "-frames:v", "1", V + "/cmp.png"], check=True)
    im = np.asarray(Image.open(V + "/cmp.png").convert("L")); xs = np.where((im > 150).any(0))[0] / im.shape[1]
    want = (min(x[0] for x in box), max(x[1] for x in box)); ok("preview matches export (width of words)", abs(xs[0] - want[0]) < .015 and abs(xs[-1] - want[1]) < .015, f"export {xs[0]:.3f}-{xs[-1]:.3f} preview {want[0]:.3f}-{want[1]:.3f}")
    # whole trailer moves on by itself
    pg.get_by_role("button", name="Play trailer").click(); time.sleep(.6)
    seen = set()
    for _ in range(60):
        seen.add(pg.evaluate("[...document.querySelectorAll('.tr-line')].findIndex(l=>l.classList.contains('on'))")); time.sleep(.2)
        if len(seen) >= 3: break
    ok("plays from line to line", len(seen) >= 3, seen)
    pg.get_by_role("button", name="Tall 9:16").click(); time.sleep(2.5); pg.screenshot(path=V + "/ui3.png")
    # a line by hand, in Twi
    pg.get_by_role("button", name="Back to the full video").click(); time.sleep(.5)
    pg.evaluate("document.querySelector('.tr-frame video').currentTime=5"); time.sleep(.4); pg.get_by_role("button", name="Mark start").click()
    pg.evaluate("document.querySelector('.tr-frame video').currentTime=8"); time.sleep(.4); pg.get_by_role("button", name="Mark end and add line").click(); time.sleep(.3)
    ok("line added by hand", pg.locator(".tr-line").count() == n + 1)
    pg.locator(".tr-body textarea").last.fill("Onyame adom nti yɛte ase"); time.sleep(.6)
    pg.get_by_role("button", name=f"Play line {n+1}").click(); pg.wait_for_function("[...document.querySelectorAll('.tr-frame .kinetic text')].some(t=>/YƐTE|ONYAME|ADOM/.test(t.textContent))", timeout=8000); ok("Twi words on screen", True)
    # captions tab and edit tab still work
    pg.get_by_role("tab", name="Edit").click(); pg.get_by_role("button", name="Add videos").locator("visible=true").first.click(); time.sleep(.8); ok("edit tab plays", pg.locator(".edit-player video").count() == 1 and "light copy" in pg.locator(".edit-timeline").inner_text())
    pg.get_by_role("tab", name="Auto captions").click(); pg.locator(".video-app .title-actions button").click(); time.sleep(1); pg.screenshot(path=V+"/ui5.png"); pg.get_by_role("button", name="Generate captions").or_(pg.get_by_role("button", name="Generate again")).click(); time.sleep(1.2)
    pg.locator(".tpl-tile:visible", has_text="Echo").click(); time.sleep(.5); pg.locator(".cue-time").nth(2).click(); pg.wait_for_function("document.querySelectorAll('.cap-frame .kinetic text').length>=2", timeout=9000); ok("big words in Auto captions", True); time.sleep(.8)
    pg.screenshot(path=V + "/ui4.png")
    pg.get_by_role("tab", name="Trailer").click(); time.sleep(.8); ok("trailer still there after other tabs", pg.locator(".tr-line").count() == n + 1)
    # drag the words to a new spot: the export burns them exactly there
    def drag(sel, dx, dy):
        r = pg.evaluate("(s)=>{const r=[...document.querySelectorAll(s)].map(e=>e.getBoundingClientRect());return [Math.min(...r.map(x=>x.left)),Math.max(...r.map(x=>x.right)),Math.min(...r.map(x=>x.top)),Math.max(...r.map(x=>x.bottom))]}", sel)
        x, y = (r[0] + r[1]) / 2, (r[2] + r[3]) / 2; pg.mouse.move(x, y); pg.mouse.down(); pg.mouse.move(x + dx / 2, y + dy / 2); pg.mouse.move(x + dx, y + dy); pg.mouse.up(); time.sleep(.8)
    pg.get_by_role("button", name="Wide 16:9").click(); time.sleep(.6); pg.get_by_role("button", name="Play line 3").click(); pg.wait_for_function("document.querySelectorAll('.tr-frame .kinetic text').length>=2", timeout=9000)
    pg.evaluate("document.querySelector('.tr-frame video').pause()"); time.sleep(.3); drag(".tr-frame .kinetic text", -150, -90); pg.screenshot(path=V + "/ui6.png")
    pos = json.loads((time.sleep(1), pg.evaluate("window.__TAURI_INTERNALS__.kept.trailer"))[1])["opts"]["position"]; ok("dragged position kept", re.match(r"0\.\d+,0\.\d+$", pos), pos)
    where = pg.evaluate("(()=>{const f=document.querySelector('.tr-frame').getBoundingClientRect();const r=[...document.querySelectorAll('.tr-frame .kinetic text')].map(e=>e.getBoundingClientRect());return [(Math.min(...r.map(x=>x.left))+Math.max(...r.map(x=>x.right)))/2/1-f.left,f.width]})()")
    run("render", tmp({**spec, "position": pos}), V + "/cmp2.mp4"); subprocess.run(["ffmpeg", "-y", "-loglevel", "error", "-ss", f"{at:.3f}", "-i", V + "/cmp2.mp4", "-frames:v", "1", V + "/cmp2.png"], check=True)
    im = np.asarray(Image.open(V + "/cmp2.png").convert("L")); xs = np.where((im > 150).any(0))[0] / im.shape[1]; ok("export puts them there", abs((xs[0] + xs[-1]) / 2 - where[0] / where[1]) < .02, f"{(xs[0]+xs[-1])/2:.3f} {where[0]/where[1]:.3f}")
    pg.get_by_role("tab", name="Auto captions").click(); time.sleep(.6); pg.locator(".tpl-tile", has_text="Classic").first.click(); time.sleep(1.2); pg.locator(".cue-time").nth(1).click(); pg.wait_for_function("document.querySelector('.cap-frame .tpl-anim')", timeout=9000)
    pg.evaluate("document.querySelector('.cap-layout video').pause()"); time.sleep(.3); drag(".cap-frame .tpl-anim", 60, -120); ok("captions dragged", pg.get_by_label("Position").locator("visible=true").last.input_value().count(",") == 1, pg.get_by_label("Position").locator("visible=true").last.input_value()); pg.screenshot(path=V + "/ui7.png")
    pg.get_by_role("tab", name="Trailer").click(); time.sleep(.6)
    pg.get_by_role("button", name="Export trailer…").click(); time.sleep(12); s = SPEC.get("job_trailer"); ok("export asks for wide and tall", s and s["wide"] and s["tall"] and len(s["spec"]["lines"]) == n + 1)
    ok("no page errors", not errs, errs[:2]); b.close()
sys.exit(0 if all(checks) else 1)
