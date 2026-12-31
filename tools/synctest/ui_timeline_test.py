"""The caption timeline and the Timeline tab, by mouse and keyboard: corrections and moved captions
survive a change of design, everything is remembered, and one video goes through cut, captions,
names and export with the words where the timeline shows them.
Env: ENGINE, CLIP, WORDS, TRAILER_BIN, CUT_BIN, FONTS."""
import os
src2 = open(os.path.join(os.path.dirname(os.path.abspath(__file__)), "ui_captions_test.py")).read()
exec(src2[src2.index("import os"):src2.index("\nwith sync_playwright()")])
CUT = os.environ["CUT_BIN"]; FONTS = os.environ.get("FONTS", os.path.abspath("public/fonts")); SEEN = {}
def cutrun(*a):
    r = subprocess.run([CUT, *a], capture_output=True, text=True)
    if r.returncode: raise RuntimeError(r.stderr[-400:])
    return r.stdout
base_engine = engine
WORK = {}
def engine(cmd, args):
    a = json.loads(args.replace('"/v/', '"' + V + '/')); SEEN[cmd] = a
    if cmd == "work_load": return json.dumps(WORK)
    if cmd == "work_save": WORK[a["key"]] = json.loads(args)["json"]; return "null"
    if cmd == "cut_open_videos": return cutrun("json", "videos", tmp(a))
    if cmd == "cut_levels": return cutrun("json", "levels", tmp(a))
    if cmd == "cut_plan": return cutrun("json", "plan", tmp(a))
    if cmd == "lower_layout": return cutrun("json", "lower", tmp(a))
    if cmd == "cut_describe": return json.dumps(a["cuts"])
    if cmd == "cut_transcribe": return json.dumps({"language": "en", "duration": 1, "words": words})
    if cmd in ("job_autocut", "job_caption_clear"): return "7"
    return base_engine(cmd, args)
MOCK = MOCK.replace("if(['caption_cues'", "if(cmd==='sound_levels') return Array.from({length:900},(_,i)=>Math.abs(Math.sin(i/7))*.6);\n  if(cmd==='cut_graded_frame') return null;\n  if(cmd==='work_missing') return []; if(cmd==='preview_source') return {src:args.path,reason:null};\n  if(cmd==='plugin:dialog|save') return args.options.defaultPath; if(['job_caption_clear','work_load','work_save','cut_open_videos','cut_levels','cut_plan','lower_layout','cut_describe','cut_transcribe','job_autocut','caption_cues'")
with sync_playwright() as p:
    b = getattr(p, ENGINE).launch(); cx = b.new_context(viewport={"width": 1440, "height": 860}); pg = cx.new_page()
    time.sleep = lambda s: pg.wait_for_timeout(s * 1000)  # so the engine can answer meanwhile
    errs = []; pg.on("pageerror", lambda e: errs.append(str(e)))
    pg.expose_function("engine", engine); pg.add_init_script(MOCK)
    def enter(tab):
        pg.goto("http://localhost:4173/"); time.sleep(1.5)
        pg.get_by_role("button", name="Video", exact=True).or_(pg.get_by_role("tab", name="Video", exact=True)).or_(pg.get_by_role("radio", name="Video", exact=True)).first.click()
        pg.get_by_role("tab", name=tab).click(); time.sleep(.5)
    side = lambda n: pg.locator(".nle-side").count() and pg.locator(".nle-side").get_by_role("tab", name=n, exact=True).click()  # settings of the Timeline tab
    design = lambda n: (side("Captions"), pg.locator(".tpl-tile").filter(has=pg.locator(f'.tpl-name:text-is("{n}")')).first.click(), time.sleep(.9))
    lst = lambda: pg.evaluate("[...document.querySelectorAll('.cue textarea')].map(e=>e.value.replace(/\\n/g,' '))")
    def items(row): return pg.evaluate("(r)=>{const h=document.querySelector('.tml-corner').getBoundingClientRect().right;return [...document.querySelectorAll('.tml-'+r+' .tml-item')].map(e=>{const b=e.getBoundingClientRect();return {id:+e.dataset.id,text:e.innerText.trim(),x:b.left,r:b.right,y:b.top+b.height/2,w:b.width}})}", row)
    def pull(i, dx, edge="move"):
        x = {"move": (i["x"] + i["r"]) / 2, "start": i["x"] + 3, "end": i["r"] - 3}[edge]
        pg.keyboard.down("Alt"); pg.mouse.move(x, i["y"]); pg.mouse.down(); pg.mouse.move(x + dx / 2, i["y"]); pg.mouse.move(x + dx, i["y"]); pg.mouse.up(); pg.keyboard.up("Alt"); time.sleep(.5)
    find = lambda row, t: next(i for i in items(row) if t.lower() in i["text"].lower())
    enter("Auto captions")
    pg.locator("button:visible", has_text=re.compile("Add videos")).first.click(); time.sleep(1.5)
    pg.get_by_role("button", name="Generate captions").first.click(); pg.wait_for_selector(".tml-captions .tml-item", timeout=20000); time.sleep(1); design("Classic")
    pg.screenshot(path=OUT + "/t1.png")
    # a correction, then other designs
    k = next(i for i, t in enumerate(lst()) if "Smith" in t); ta = pg.locator(".cue textarea").nth(k); ta.fill(ta.input_value().replace("Smith", "Prophet Kwame Smith")); time.sleep(.4)
    keep = []
    for d in ("Impact", "Hormozi", "Box", "Classic"): design(d); keep.append("prophet kwame smith" in " ".join(lst()).lower())
    ok("corrections stay in every design", all(keep), keep)
    # move, pull, and change design
    a = find("captions", "inviting"); pull(a, 40); m = find("captions", "inviting"); ok("caption dragged", 34 < m["x"] - a["x"] < 46 and abs(m["w"] - a["w"]) < 3, (a, m))
    design("Box"); m2 = find("captions", "inviting"); ok("and still there in another design", abs(m2["x"] - m["x"]) < 2, (m, m2))
    e = find("captions", "Restoration"); pull(e, 14, "end"); e2 = find("captions", "Restoration"); ok("edge pulled", 9 < e2["r"] - e["r"] < 19, (e, e2))
    n = len(items("captions")); find_y = find("captions", "inviting"); pg.mouse.click((find_y["x"] + find_y["r"]) / 2, find_y["y"]); time.sleep(.3)
    pg.get_by_role("button", name="Split", exact=True).click(); time.sleep(.3); s1 = len(items("captions")); pg.get_by_role("button", name="Join next").click(); time.sleep(.3); ok("split and joined", s1 == n + 1 and len(items("captions")) == n, (n, s1))
    f = items("captions")[0]["x"]; [pg.get_by_role("button", name="0.1 s later").click() for _ in range(5)]; time.sleep(.4); ok("all captions later", items("captions")[0]["x"] > f + 3)
    pg.get_by_role("button", name="Zoom in").click(); pg.get_by_role("button", name="Zoom in").click(); time.sleep(.4); pg.screenshot(path=OUT + "/t2.png"); pg.get_by_role("button", name="All", exact=True).click(); time.sleep(.3)
    [pg.get_by_role("button", name="Undo").click() for _ in range(5)]; time.sleep(.4); ok("undo", abs(items("captions")[0]["x"] - f) < 1, (f, items("captions")[0]["x"]))
    before = lst(); time.sleep(1.2)
    # close and open again
    CALL = len(SEEN); enter("Auto captions"); pg.locator("button:visible", has_text=re.compile("Add videos")).first.click(); pg.wait_for_selector(".tml-captions .tml-item", timeout=9000); time.sleep(.8); design("Box"); ok("remembered after closing", lst() == before, (lst()[:3], before[:3]))
    # captions alone, for Premiere
    pg.get_by_role("button", name="Captions for Premiere…").click(); time.sleep(.6); cl = SEEN.get("job_caption_clear") or {}; ok("captions for Premiere", cl.get("dest", "").endswith(".mov") and cl["captions"]["template"] == "box" and "Kwame" in json.dumps(cl["captions"]["cues"]) and cl["png"] is False, str(cl)[:200])
    # on to the Timeline
    pg.get_by_role("button", name="Keep editing in the Timeline").click(); pg.wait_for_selector(".tml-picture .tml-item", timeout=9000); time.sleep(1.5); pg.screenshot(path=OUT + "/t3.png")
    c0 = items("captions"); ok("captions came along", len(c0) >= len(before) - 1 and "Kwame" in " ".join(i["text"] for i in c0), len(c0)); ok("one shot to start with", len(items("picture")) == 1)
    ruler = pg.locator(".tml-ruler").bounding_box(); x0 = pg.locator(".tml-corner").first.bounding_box(); left = x0["x"] + x0["width"]; dur = words[-1]["end"] + 0; total = json.loads(json.dumps(SEEN["cut_levels"]["parts"]))[0][1]
    pps = (items("picture")[0]["r"] - left + 1) / total; go = lambda t: (pg.mouse.click(left + t * pps, ruler["y"] + 10), time.sleep(.4))
    go(9.2); pg.get_by_role("button", name="Split here").click(); go(13.9); pg.get_by_role("button", name="Split here").click(); time.sleep(.4); ok("two cuts, three shots", len(items("picture")) == 3)
    lead = find("captions", "Justice"); mid = items("picture")[1]; pg.mouse.click((mid["x"] + mid["r"]) / 2, mid["y"]); pg.get_by_role("button", name="Take out this shot").click(); time.sleep(1.2)
    lead2 = find("captions", "Justice"); pps2 = (items("picture")[-1]["r"] - left + 1) / (total - 4.7); ok("captions close up with the picture", len(items("picture")) == 2 and abs((lead["x"] - left) / pps - 4.7 - (lead2["x"] - left) / pps2) < .12 and "cross over" not in " ".join(i["text"] for i in items("captions")), ((lead["x"] - left) / pps, (lead2["x"] - left) / pps2)); pg.screenshot(path=OUT + "/t4.png")
    pg.locator(".tml-mark").first.click(); time.sleep(.3); pg.get_by_role("button", name="Put it back").click(); time.sleep(1.2); ok("put back, words too", "cross over" in " ".join(i["text"] for i in items("captions")))
    pg.get_by_role("button", name="Undo").click(); time.sleep(1.2); ok("undone", len(items("picture")) == 2)
    # name on the timeline
    row = pg.locator(".tml-names").bounding_box(); pg.mouse.dblclick(left + 40, row["y"] + 12); time.sleep(.4); pg.keyboard.type("Pastor Smith"); time.sleep(.4); nm = items("names")[0]; pull(nm, 30); ok("name dragged", 24 < items("names")[0]["x"] - nm["x"] < 36)
    m = find("captions", "leadership"); pull(m, 20); m3 = find("captions", "leadership"); design("Classic"); m4 = find("captions", "leadership"); ok("moved here, kept in another design", 15 < m3["x"] - m["x"] < 25 and abs(m4["x"] - m3["x"]) < 2, (m["x"], m3["x"], m4["x"]))
    pg.keyboard.press("Space"); time.sleep(3); ok("plays", pg.evaluate("[...document.querySelectorAll('.ac-frame video')].some(v=>!v.paused&&v.currentTime>0)")); pg.keyboard.press("Space"); time.sleep(.4); pg.screenshot(path=OUT + "/t5.png")
    side("Export"); pg.get_by_role("button", name="Export…").click(); pg.locator(".xw").get_by_role("button", name="Both").click(); pg.locator(".xw").get_by_role("button", name="Export", exact=True).click(); time.sleep(3); pg.screenshot(path=OUT + "/t6.png"); job = SEEN["job_autocut"]
    cp = job["spec"]["captions"]; tc = job["shape"]["tall_captions"]; ok("tall has its own captions", tc and max(len(l) for c in tc["cues"] for l in c["text"].split("\n")) <= max(len(l) for c in cp["cues"] for l in c["text"].split("\n")))
    out = OUT + "/tl.mp4"; cutrun("json", "render", tmp({"scene": job["scene"], "spec": {**job["spec"], "draft": True}}), out, FONTS); cutrun("json", "render", tmp({"scene": job["scene"], "spec": {**job["spec"], "draft": True, "captions": None}}), OUT + "/tl0.mp4", FONTS)
    fr = lambda f: np.frombuffer(subprocess.check_output(["ffmpeg", "-v", "error", "-i", f, "-vf", "fps=25,scale=480:270,format=gray", "-f", "rawvideo", "-"]), np.uint8).reshape(-1, 270, 480).astype(int)
    A, B = fr(out), fr(OUT + "/tl0.mp4"); on = (abs(A - B) > 60).sum((1, 2)) > 60; wrong = 0; tot = 0
    for i in range(len(on)):
        t = i / 25; inside = any(c["start"] + .16 < t < c["end"] - .16 for c in cp["cues"]); outside = not any(c["start"] - .06 < t < c["end"] + .06 for c in cp["cues"])
        if inside or outside: tot += 1; wrong += bool(on[i]) != inside
    ok("export shows each caption at its time", tot > 300 and wrong <= tot * .01, f"{wrong} of {tot} frames wrong")
    time.sleep(1); enter("Timeline"); time.sleep(2); ok("the whole edit is remembered", len(items("picture")) == 2 and len(items("names")) == 1 and "Kwame" in " ".join(i["text"] for i in items("captions")))
    ok("no page errors", not [e for e in errs if "abort" not in e.lower()], errs[:3]); b.close()
sys.exit(0 if all(checks) else 1)
