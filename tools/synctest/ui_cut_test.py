"""Auto cut tab with the real engine behind a stand-in app shell: open a synced timeline, cut,
play it (does the picture on screen match the plan, frame stamps read back), change shots,
names, export. Needs `vite preview` on 4173, the media-core `multicam` example, and VTEST/mc made
by tools/synctest/mk_two_cameras.py."""
import json, os, subprocess, sys, tempfile, time, http.server, threading, functools, re, io
from playwright.sync_api import sync_playwright
from PIL import Image
import numpy as np
V = os.environ.get("VTEST", "/home/claude/vtest") + "/mc"
BIN = os.environ.get("CUT_BIN", "/home/claude/target/release/examples/multicam")
src = open(os.path.join(os.path.dirname(os.path.abspath(__file__)), "ui_trailer_test.py")).read()
exec(src[src.index("class H("):src.index("threading.Thread(")])
threading.Thread(target=http.server.ThreadingHTTPServer(("", 4198), functools.partial(H, directory=V)).serve_forever, daemon=True).start()
def run(*a):
    r = subprocess.run([BIN, *a], capture_output=True, text=True)
    if r.returncode: raise RuntimeError(r.stderr[-400:])
    return r.stdout
def tmp(o):
    f = tempfile.NamedTemporaryFile("w", suffix=".json", delete=False); json.dump(o, f); f.close(); return f.name
CALLS = {}
def engine(cmd, args):
    a = json.loads(args); CALLS.setdefault(cmd, []).append(a)
    if cmd == "cut_plan": return run("json", "plan", tmp(a))
    if cmd == "cut_levels": return run("json", "levels", tmp(a))
    if cmd == "lower_layout": return run("json", "lower", tmp(a))
    if cmd == "cut_save_xml": run("json", "xml", tmp(a), V + "/ui_cut.xml"); return '"x"'
    if cmd == "cut_describe": return json.dumps(a["cuts"])
    if cmd in ("cut_draft", "job_autocut"):
        run("json", "render", tmp({"scene": a["scene"], "spec": {**a["spec"], "draft": True}}), V + "/ui_out.mp4")
        subprocess.run(["ffmpeg", "-y", "-loglevel", "error", "-i", V + "/ui_out.mp4", "-c:v", "libvpx", "-deadline", "realtime", "-cpu-used", "8", "-b:v", "2M", "-c:a", "libopus", V + "/ui_out.webm"], check=True)
        return json.dumps("ui_out.mp4") if cmd == "cut_draft" else "7"
    return "null"
os.chdir(V)
scene = json.load(open("syn.json"))
for s in scene["sources"]: s["path"] = os.path.abspath(s["path"])
if not scene.get("extra"): scene["extra"] = [False] * len(scene["sections"])
for c in ("camA/A001", "camB/B001"):
    o = c.split("/")[1] + ".webm"
    if not os.path.exists(o): subprocess.run(["ffmpeg", "-y", "-loglevel", "error", "-i", c + ".MP4", "-vf", "scale=960:-2", "-c:v", "libvpx", "-deadline", "realtime", "-cpu-used", "8", "-b:v", "3M", "-g", "12", "-c:a", "libopus", o], check=True)
MOCK = """
let cb=0; window.__TAURI_EVENT_PLUGIN_INTERNALS__={unregisterListener:()=>{}};
window.__TAURI_INTERNALS__={ transformCallback:(f)=>{const id=++cb;window['_'+id]=f;return id;}, unregisterCallback:()=>{},
 convertFileSrc:(p)=>'http://localhost:4198/'+p.split('/').pop().replace(/\\.(MP4|mp4)$/,'.webm'),
 metadata:{currentWindow:{label:'main'},currentWebview:{label:'main'}},
 invoke: async (cmd,args)=>{
  if(cmd==='plugin:dialog|open') return args.options.directory?'/v/out':'/v/wedding.xml';
  if(cmd==='plugin:dialog|save') return '/v/cut.xml';
  if(cmd==='cut_open_xml'){ if(!args.folder&&!window.asked){window.asked=1;return {scene:null,clips:2,missing:[]};} return {scene:%s,clips:2,missing:[]}; }
  if(cmd==='caption_models') return [];
  if(cmd==='list_looks') return [{id:'natural',name:'Natural',description:''},{id:'warm',name:'Warm',description:''}];
  if(['cut_plan','cut_levels','cut_describe','cut_draft','cut_save_xml','job_autocut','lower_layout'].includes(cmd)) return JSON.parse(await window.engine(cmd,JSON.stringify(args)));
  if(cmd==='edit_graded_frame'||cmd==='cut_graded_frame'||cmd==='catalog_load'||cmd==='preview_source') return null;
  if(cmd&&cmd.startsWith('plugin:event')) return 1;
  return [];
 }};
""" % json.dumps(scene)
checks = []
def ok(n, c, x=""):
    checks.append(bool(c)); print("PASS" if c else "FAIL", n, x)
def stamp(pg):
    """(camera by tint, shared frame number) read off the picture on screen."""
    im = np.asarray(Image.open(io.BytesIO(pg.locator(".ac-frame").screenshot())).convert("L")).astype(float); k = im.shape[1] / 1920
    f = lambda x, y: im[int((y - 8) * k):int((y + 8) * k) + 1, int((x - 8) * k):int((x + 8) * k) + 1].mean() > 120
    return sum(1 << i for i in range(11) if f(40 + i * 44, 40))
with sync_playwright() as p:
    b = p.chromium.launch(args=["--autoplay-policy=no-user-gesture-required"]); pg = b.new_page(viewport={"width": 1440, "height": 900})
    side = lambda n: pg.locator(".nle-side").get_by_role("tab", name=n, exact=True).click()
    errs = []; pg.on("pageerror", lambda e: errs.append(str(e)))
    pg.expose_function("engine", engine); pg.add_init_script(MOCK); pg.goto("http://localhost:4173/"); time.sleep(1.2)
    pg.get_by_role("button", name="Video", exact=True).or_(pg.get_by_role("tab", name="Video", exact=True)).or_(pg.get_by_role("radio", name="Video", exact=True)).first.click()
    pg.get_by_role("tab", name="Timeline").click(); pg.screenshot(path=V + "/c1.png")
    pg.get_by_role("button", name="Open a synced timeline").click(); pg.get_by_role("button", name="Choose the folder").click()
    pg.wait_for_selector(".ac-line"); time.sleep(1); pg.screenshot(path=V + "/c2.png")
    pg.get_by_role("button", name="Auto cut", exact=True).last.click(); pg.wait_for_selector(".tml-picture .tml-item", timeout=60000); time.sleep(1)
    shots = pg.locator(".tml-picture .tml-item"); gone = pg.locator(".tml-mark"); n = shots.count(); ok("shots", n >= 5, n); ok("silence taken out", gone.count() == 1)
    pg.locator(".ac-tag").evaluate("e=>e.style.display='none'")
    plan = json.loads(run("json", "plan", tmp(CALLS["cut_plan"][-1]))); total = sum(c["end"] - c["start"] for c in plan["cuts"])
    geo = lambda: pg.evaluate("(()=>{const l=document.querySelector('.tml-corner').getBoundingClientRect().right;const e=[...document.querySelectorAll('.tml-picture .tml-item')].map(x=>x.getBoundingClientRect());return {l,y:e[0].top+e[0].height/2,x:e.map(b=>[b.left,b.right])}})()")
    def shared(u):
        for c in plan["cuts"]:
            if u < c["end"] - c["start"]: return c["start"] + u
            u -= c["end"] - c["start"]
        return plan["cuts"][-1]["end"]
    g = geo(); pps = (g["x"][-1][1] - g["l"] + 1) / total
    # play and compare what is on screen with the playhead and the plan
    pg.evaluate("window.seeks=0;document.addEventListener('seeking',()=>window.seeks++,true)"); pg.keyboard.press("Space"); seen = []; t0 = time.time()
    while time.time() - t0 < 50:
        k = stamp(pg); u = pg.evaluate("new DOMMatrix(getComputedStyle(document.querySelector('.tml-head')).transform).m41") / pps
        seen.append((k / 25, shared(u))); time.sleep(.25)
        if seen[-1][1] > 45: break
    lag = [abs(s[0] - s[1]) for s in seen]; good = np.mean([l < .35 for l in lag]); ok("picture follows the playhead", good > .9, f"{good:.2f} of {len(lag)} looks, median {np.median(lag)*1000:.0f} ms, worst {max(lag):.2f}s")
    k = pg.evaluate("seeks"); ok("no needless seeking", k <= n * 2 + 3, f"{k} for {n} shots")
    cams = [next(c["camera"] for c in plan["cuts"] if s[1] <= c["end"]) for s in seen]; ok("both cameras shown while playing", len(set(cams)) == 2)
    ok("jumps over the silence", not any(29.5 < s[1] < 31.5 for s in seen))
    pg.keyboard.press("Space"); time.sleep(.6); pg.screenshot(path=V + "/c3.png")
    def shot(i): g = geo(); pg.mouse.click((g["x"][i][0] + g["x"][i][1]) / 2, g["y"]); time.sleep(.3)
    colour = lambda i: shots.nth(i).evaluate("e=>e.style.background")
    shot(1); c0 = colour(1); other = "camA" if plan["cuts"][1]["camera"] == 1 else "camB"; pg.locator(".tml-tools").get_by_role("button", name=other).click(); time.sleep(.3); ok("camera changed on one shot", colour(1) != c0 and shots.count() == n)
    pg.get_by_role("button", name="Undo").click(); time.sleep(.3); ok("undo", colour(1) == c0)
    # pull the moment of a switch: the next shot gives way, the length stays
    i = next(i for i in range(n - 1) if abs(plan["cuts"][i]["end"] - plan["cuts"][i + 1]["start"]) < .001); g = geo(); x = g["x"][i][1] - 3; pg.keyboard.down("Alt"); pg.mouse.move(x, g["y"]); pg.mouse.down(); pg.mouse.move(x - 5, g["y"]); pg.mouse.move(x - 9, g["y"]); pg.mouse.up(); pg.keyboard.up("Alt"); time.sleep(.4); h = geo()
    ok("switch moved", -11 < h["x"][i][1] - g["x"][i][1] < -7 and abs(h["x"][i + 1][0] - g["x"][i + 1][0] + 9) < 2 and abs(h["x"][-1][1] - g["x"][-1][1]) < 1); pg.get_by_role("button", name="Undo").click(); time.sleep(.3)
    shot(n - 2); pg.get_by_role("button", name="Take out this shot").click(); time.sleep(.3); ok("shot taken out", shots.count() == n - 1 and gone.count() == 2)
    gone.first.click(); time.sleep(.3); ok("says why", "Long silence" in pg.locator(".tml-tools").inner_text()); pg.get_by_role("button", name="Put it back").click(); time.sleep(.3); ok("put back", gone.count() == 1)
    pg.get_by_role("slider", name="Position in the video").click(position={"x": 90, "y": 10}); time.sleep(.3)
    side("Names"); pg.get_by_role("button", name="Add a name").click(); pg.locator(".panel").get_by_label("Name", exact=True).fill("Pastor Smith Ɔsɛe"); pg.get_by_label("Title", exact=True).fill("Prophetic Prayer Network")
    pg.get_by_role("button", name=re.compile("Comes in at")).click(); time.sleep(1.2); pg.screenshot(path=V + "/c4.png"); ok("name on screen", pg.locator(".ac-frame .lower text").count() == 2)
    side("Export"); pg.get_by_role("button", name="See tall").click(); time.sleep(1); pg.screenshot(path=V + "/c5.png"); pg.get_by_role("button", name="See wide").click()
    pg.get_by_role("button", name="Timeline (XML)…").click(); time.sleep(1); ok("cut timeline saved", os.path.exists("ui_cut.xml"))
    pg.get_by_role("button", name="Export…").click(); pg.locator(".xw").get_by_role("button", name="Export", exact=True).click(); t0 = time.time()
    while "job_autocut" not in CALLS and time.time() - t0 < 5: time.sleep(.2)
    time.sleep(25); a = CALLS["job_autocut"][0]; want = sum(c["end"] - c["start"] for c in a["spec"]["cuts"])
    d = float(subprocess.check_output(["ffprobe", "-v", "error", "-show_entries", "format=duration", "-of", "csv=p=0", "ui_out.mp4"])); ok("export is as long as planned", abs(d - want) < .1, f"{d:.2f} {want:.2f}")
    st = a["spec"]["lowers"][0]["start"]; subprocess.run(["ffmpeg", "-y", "-loglevel", "error", "-ss", f"{st+1.5}", "-i", "ui_out.mp4", "-frames:v", "1", "c6.png"], check=True)
    ok("no page errors", not errs, errs[:2]); b.close()
sys.exit(0 if all(checks) else 1)
