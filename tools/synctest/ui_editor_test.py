"""The editor: Project, Source, Program, Effects and the full timeline, by mouse and keyboard, then
the export of exactly what was made and the folder for Premiere. Env as ui_timeline_test.py;
BROLL = a second video."""
import os
src4 = open(os.path.join(os.path.dirname(os.path.abspath(__file__)), "ui_timeline_test.py")).read()
exec(src4[src4.index("import os"):src4.index("\nwith sync_playwright()")])
import base64, shutil
FF = lambda *a: subprocess.run(["ffmpeg", "-y", "-v", "error", *a], check=True)
shutil.copy(os.environ.get("BROLL", os.environ["CLIP"]), V + "/broll.mp4"); FF("-ss", "20", "-i", V + "/broll.mp4", "-frames:v", "1", V + "/photo.jpg"); FF("-f", "lavfi", "-i", "sine=f=330:d=40", V + "/music.mp3")
def media(p):
    j = json.loads(subprocess.check_output(["ffprobe", "-v", "error", "-show_streams", "-show_format", "-of", "json", V + "/" + p.split("/")[-1]])); st = {x["codec_type"]: x for x in j["streams"]}; v = st.get("video"); photo = p.endswith("jpg")
    return {"path": p, "kind": "photo" if photo else "video" if v else "sound", "info": {"path": p, "duration": 0 if photo else float(j["format"]["duration"]), "has_video": bool(v), "has_audio": "audio" in st and not photo, "width": v["width"] if v else 0, "height": v["height"] if v else 0, "fps_num": 25 if v else 0, "fps_den": 1, "audio_channels": 2, "sample_rate": 48000, "timecode": None}}
eng4 = engine
def engine(cmd, args):
    a = json.loads(args)
    if cmd == "project_media": return json.dumps([media(p) for p in a["paths"]])
    if cmd == "clip_thumb":
        f = V + "/" + a["path"].split("/")[-1]; r = subprocess.run(["ffmpeg", "-v", "error", *(["-ss", str(a["time"])] if a["time"] else []), "-i", f, "-frames:v", "1", "-vf", "scale=160:-2", "-f", "image2pipe", "-c:v", "mjpeg", "-"], capture_output=True).stdout
        return json.dumps("data:image/jpeg;base64," + base64.b64encode(r).decode())
    if cmd in ("job_premiere", "cut_save_xml"): SEEN[cmd] = json.loads(args.replace('"/v/', '"' + V + '/')); return "8"
    return eng4(cmd, args)
MOCK = MOCK.replace("if(cmd==='plugin:dialog|open')", "if(cmd==='plugin:dialog|open'&&args.options.title.startsWith('Add clips')) return ['/v/broll.mp4','/v/photo.jpg','/v/music.mp3'];\n  if(cmd==='plugin:dialog|open')", 1).replace("['job_caption_clear',", "['project_media','clip_thumb','job_premiere','cut_save_xml','job_caption_clear',", 1)
with sync_playwright() as p:
    b = getattr(p, ENGINE).launch(); cx = b.new_context(viewport={"width": 1440, "height": 860}); pg = cx.new_page()
    time.sleep = lambda s: pg.wait_for_timeout(s * 1000)
    errs = []; pg.on("pageerror", lambda e: errs.append(str(e))); pg.on("console", lambda m: m.type == "error" and "404" not in m.text and errs.append(m.text))
    pg.expose_function("engine", engine); pg.add_init_script(MOCK)
    shot = lambda n: pg.screenshot(path=f"{OUT}/ed_{n}.png")
    def items(row): return pg.evaluate("(r)=>[...document.querySelectorAll('.tml-'+r+' .tml-item')].map(e=>{const b=e.getBoundingClientRect();return {id:+e.dataset.id,text:e.innerText.trim(),x:b.left,r:b.right,y:b.top+b.height/2,w:b.width,fx:!!e.querySelector('em'),into:!!e.querySelector('.tml-into')}})", row)
    def haul(sel, x, y):
        q = pg.locator(sel).first; q.scroll_into_view_if_needed(); h = q.bounding_box(); pg.mouse.move(h["x"] + 30, h["y"] + h["height"] / 2); pg.mouse.down(); pg.mouse.move(h["x"] + 45, h["y"] - 6); pg.mouse.move(x, y, steps=4); time.sleep(.1); pg.mouse.up(); time.sleep(.6)
    side = lambda n: pg.locator(".nle-side").get_by_role("tab", name=n, exact=True).click()
    lay = lambda: pg.evaluate("(()=>{const v=document.querySelector('.ac-frame video.front');const l=v.closest('.lay');return {t:v.currentTime,filter:getComputedStyle(l.children[0]).filter,move:getComputedStyle(l.children[0].firstElementChild).transform,veil:getComputedStyle(l.children[1]).backgroundImage,bar:l.children[2].getBoundingClientRect().height,src:v.dataset.path||v.dataset.photo}})()")
    pg.goto("http://localhost:4173/"); time.sleep(1.5); pg.get_by_role("tab", name="Video", exact=True).click(); pg.get_by_role("tab", name="Timeline").click(); time.sleep(.5)
    pg.get_by_role("button", name="Open a video…").click(); pg.wait_for_selector(".tml-picture .tml-item", timeout=9000); time.sleep(1.5); shot(1)
    pg.get_by_role("button", name="Add files…").click(); time.sleep(1.5); ok("project has all kinds", pg.locator(".pj-list li").count() == 4, pg.locator(".pj-list li").all_inner_texts())
    R = lambda: pg.locator(".tml-ruler").bounding_box(); C = pg.locator(".tml-corner").first.bounding_box(); left = C["x"] + C["width"]; total = lambda: json.loads(WORK["timeline"])["plan"]; dur = media("/v/sermon.mp4")["info"]["duration"]
    pps = (items("picture")[-1]["r"] - left + 1) / dur; go = lambda t: (pg.mouse.click(left + t * pps, R()["y"] + 10), time.sleep(.4))
    # cutting tool
    pg.get_by_role("button", name=re.compile("Cutting tool")).click(); it = items("picture")[0]; pg.mouse.click(left + 10 * pps, it["y"]); time.sleep(.3); pg.mouse.click(left + 20 * pps, it["y"]); time.sleep(.3); pg.keyboard.press("v"); ok("cutting tool: three clips", len(items("picture")) == 3)
    # source: mark in and out, insert
    pg.locator(".pj-list li", has_text="broll").dblclick(); time.sleep(1.2); pg.evaluate("document.querySelector('.mon.source video').currentTime=2"); time.sleep(.4); pg.keyboard.press("i"); pg.evaluate("document.querySelector('.mon.source video').currentTime=5"); time.sleep(.4); pg.keyboard.press("o"); time.sleep(.3); ok("marked 3 s", "00:00:03:00" in pg.locator(".mon.source .mon-tools").inner_text(), pg.locator(".mon.source .mon-tools").inner_text()); shot(2)
    go(10.0); pg.locator(".mon.source .mon-line").click(position={"x": 5, "y": 5}); pg.keyboard.press(","); time.sleep(1); cuts = json.loads(json.dumps(items("picture"))); ok("inserted between clips", len(cuts) == 4 and "broll" in cuts[1]["text"], [c["text"] for c in cuts]); ok("program shows it", "broll" in lay()["src"], lay())
    # photo over the video, by dragging; music under it
    pps2 = (items("picture")[-1]["r"] - left + 1) / (dur + 3); row = pg.locator(".tml-overs").bounding_box(); haul('.pj-list li:has-text("photo")', left + 16 * pps2, row["y"] + 20); ok("picture on V2", len(items("overs")) == 1 and abs(items("overs")[0]["w"] / pps2 - 5) < .3, items("overs"))
    row = pg.locator(".tml-music").bounding_box(); haul('.pj-list li:has-text("music")', left + 2 * pps2, row["y"] + 12); ok("music on A2", len(items("music")) == 1, items("music")); pg.locator(".fx-row", has_text="Volume").locator("input").fill("60")
    # move a clip to another place
    c = items("picture"); pg.mouse.move(c[3]["x"] + 40, c[3]["y"]); pg.mouse.down(); pg.mouse.move(left + 3 * pps2, c[3]["y"], steps=6); pg.mouse.up(); time.sleep(1.2); d = items("picture"); ok("last clip moved to the front", len(d) == 4 and abs(d[0]["w"] - c[3]["w"]) < 2 and "broll" in d[2]["text"], [x["text"] for x in d]); pg.get_by_role("button", name="Undo", exact=True).first.click(); time.sleep(.8); ok("and undone", "broll" in items("picture")[1]["text"])
    # effects and transitions
    pg.locator(".nle-lib").get_by_role("tab", name="Effects").click(); time.sleep(.3); c = items("picture"); haul('[data-fx="bw"]', (c[0]["x"] + c[0]["r"]) / 2, c[0]["y"]); go(4); ok("black & white, seen at once", "grayscale(1)" in lay()["filter"] and items("picture")[0]["fx"], lay()["filter"])
    haul('[data-fx="dissolve"]', c[1]["x"] + 6, c[1]["y"]); ok("transition where the clips meet", items("picture")[1]["into"]); c = items("picture"); haul('[data-fx="slideleft"]', c[2]["r"] - 6, c[2]["y"]); ok("dropped at the end of a clip it goes to the next", items("picture")[3]["into"] and not items("picture")[2]["into"])
    c = items("picture"); pg.mouse.click((c[2]["x"] + c[2]["r"]) / 2, c[2]["y"]); time.sleep(.3); pg.locator('[data-fx="zoomin"]').dblclick(); pg.locator('[data-fx="bars"]').dblclick(); pg.locator('[data-fx="vignette"]').dblclick(); time.sleep(.4); pg.locator(".fx-row", has_text="How far").locator("input").fill("40"); pg.locator(".fx-row", has_text="Left / right").locator("input").fill("5"); time.sleep(.5); x = lay(); ok("zoom, bars and dark edges", x["move"].startswith("matrix(1.") and x["bar"] > 10 and "radial" in x["veil"], x); shot(3)
    side("Names"); go(1); pg.get_by_role("button", name="Add a name…").click(); pg.get_by_label("Name", exact=True).fill("Pastor Smith"); side("Captions"); pg.get_by_role("button", name="Generate captions").click(); pg.wait_for_selector(".tml-captions .tml-item", timeout=20000); time.sleep(1.5)
    # play over the dissolve
    pg.evaluate("window.two=0;(function f(){const l=[...document.querySelectorAll('.ac-stack>.lay:not(.over)')];if(l.every(x=>getComputedStyle(x).visibility==='visible'))two++;requestAnimationFrame(f)})()"); go(8.6); pg.keyboard.press("Space"); seen = set()
    for _ in range(26): time.sleep(.2); seen.add((lay()["src"] or "").split("/")[-1])
    ok("plays through the cut and the dissolve", {"sermon.mp4", "broll.mp4"} <= seen and pg.evaluate("two") > 3, (seen, pg.evaluate("two"))); go(17); time.sleep(.8); ok("picture lies over", pg.evaluate("getComputedStyle(document.querySelector('.lay.over')).visibility") == "visible"); pg.keyboard.press("Escape"); time.sleep(.2); pg.evaluate("[...document.querySelectorAll('.program .tool')].find(b=>b.ariaLabel==='Pause')?.click()"); time.sleep(.8); shot(4)
    pg.get_by_role("button", name="Hide Over").count(); pg.locator(".tml-overs .tml-eye").click(); time.sleep(.4); ok("track hidden", pg.evaluate("getComputedStyle(document.querySelector('.lay.over')).visibility") == "hidden"); pg.locator(".tml-overs .tml-eye").click(); time.sleep(.4)
    # what is seen is what is exported: compare frames
    side("Export"); pg.get_by_role("button", name="Export…").click(); pg.locator(".xw").get_by_role("button", name="Export", exact=True).click(); time.sleep(2); job = SEEN["job_autocut"]; out = OUT + "/ed.mp4"; json.dump(job, open(OUT + "/ed_job.json", "w")); cutrun("json", "render", tmp({"scene": job["scene"], "spec": job["spec"]}), out, FONTS)
    pg.get_by_role("button", name="Make a Premiere folder…").click(); time.sleep(1); prem = SEEN["job_premiere"]; shutil.rmtree(OUT + "/prem", ignore_errors=True); made = cutrun("json", "premiere", tmp({"scene": prem["scene"], "spec": prem["spec"]}), OUT + "/prem"); ok("Premiere folder", all(x in made for x in (".xml", "captions.mov", "names.mov", ".srt")), made)
    from PIL import Image, ImageStat, ImageChops
    diffs = {}; FPS = eval(subprocess.check_output(["ffprobe", "-v", "error", "-select_streams", "v:0", "-show_entries", "stream=r_frame_rate", "-of", "csv=p=0", V + "/sermon.mp4"], text=True).strip().strip(","))
    for t in (4.0, 9.4, 10.6, 14.0, 17.0, 23.3, 27.0):
        go(t); time.sleep(1.4); u = pg.evaluate("(()=>{const m=document.querySelector('.program .mon-code').innerText.split(':').map(Number);return m[0]*3600+m[1]*60+m[2]+m[3]/FPS})()".replace("FPS", str(FPS))); f = pg.locator(".ac-frame"); f.screenshot(path=OUT + "/_a.png"); A = Image.open(OUT + "/_a.png").convert("RGB"); FF("-ss", f"{u + .001:.3f}", "-i", out, "-frames:v", "1", OUT + "/_b.png"); B = Image.open(OUT + "/_b.png").convert("RGB").resize(A.size); d = ImageChops.difference(A, B); diffs[t] = round(sum(ImageStat.Stat(d).mean) / 3, 1)
        w = Image.new("RGB", (A.width * 2, A.height)); w.paste(A, (0, 0)); w.paste(B, (A.width, 0)); w.save(f"{OUT}/ed_cmp_{t}.png")
    ok("screen and export match", max(diffs.values()) < 6, diffs)
    time.sleep(1); pg.goto("http://localhost:4173/"); time.sleep(3); ok("all back after a restart", (len(items("picture")), len(items("overs")), len(items("music")), sum(i["fx"] for i in items("picture")), sum(i["into"] for i in items("picture"))) == (4, 1, 1, 2, 2), (len(items("picture")), len(items("overs")), len(items("music")))); shot(5)
    ok("no page errors", not [e for e in errs if "abort" not in e.lower()], errs[:4]); b.close()
sys.exit(0 if all(checks) else 1)
