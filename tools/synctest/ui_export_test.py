"""Volume and the Export window: the sound of one clip, of all clips and of the track is pulled up
and down and heard at once; every choice in the window reaches the engine, which makes the file;
and a running export says how far it is. Env as ui_timeline_test.py; BROLL = a second video."""
import os
src5 = open(os.path.join(os.path.dirname(os.path.abspath(__file__)), "ui_editor_test.py")).read()
exec(src5[src5.index("import os"):src5.index("\nwith sync_playwright()")])
MOCK = MOCK.replace("if(cmd==='work_missing') return [];", "if(cmd==='work_missing') return args.paths.filter(p=>p.includes('_edit'));", 1).replace("'job_caption_clear',", "'job_edit_export','job_again','job_caption_clear',", 1); MOCK = MOCK.replace("options.title.startsWith", "options.title?.startsWith"); assert "_edit" in MOCK and "'job_edit_export'" in MOCK
MOCK = MOCK.replace("transformCallback:", "HEAR: (window.HEAR={}), transformCallback:", 1)
LISTEN = "(()=>{const t=window.__TAURI_INTERNALS__;const was=t.invoke;t.invoke=(c,a)=>{if(c==='plugin:event|listen'){(window.HEAR[a.event]??=[]).push(a.handler)}return was(c,a)}})()"
DIR = OUT + "/made"; shutil.rmtree(DIR, ignore_errors=True); os.makedirs(DIR)
eng5 = engine
def engine(cmd, args):
    if cmd in ("job_edit_export", "job_again"): SEEN[cmd] = json.loads(args); return "9"
    return eng5(cmd, args)
def level(f, a, n):
    r = subprocess.run(["ffmpeg", "-hide_banner", "-ss", str(a), "-t", str(n), "-i", f, "-vn", "-af", "volumedetect", "-f", "null", "-"], capture_output=True, text=True).stderr
    return float(re.search(r"mean_volume: (\S+)", r).group(1))
def probe(f):
    j = json.loads(subprocess.check_output(["ffprobe", "-v", "error", "-show_streams", "-show_format", "-of", "json", f])); return {x["codec_type"]: x for x in j["streams"]}, float(j["format"]["duration"]), int(j["format"]["size"])
with sync_playwright() as p:
    b = getattr(p, ENGINE).launch(); cx = b.new_context(viewport={"width": 1440, "height": 860}); pg = cx.new_page()
    time.sleep = lambda s: pg.wait_for_timeout(s * 1000)
    errs = []; pg.on("pageerror", lambda e: errs.append(str(e))); pg.on("console", lambda m: m.type == "error" and "404" not in m.text and errs.append(m.text))
    pg.expose_function("engine", engine); pg.add_init_script(MOCK); pg.add_init_script(LISTEN)
    shot = lambda n: pg.screenshot(path=f"{OUT}/ex_{n}.png")
    box = lambda s: pg.locator(s).first.bounding_box()
    plan = lambda: json.loads(WORK["timeline"])
    vols = lambda: [next((f["p"].get("vol", 100) for f in c.get("fx") or [] if f["id"] == "volume"), 100) for c in plan()["plan"]["cuts"]]
    heard = lambda: pg.evaluate("(()=>{const v=[...document.querySelectorAll('.ac-stack>.lay:not(.over) video')].find(v=>!v.paused);return v?[+v.volume.toFixed(3),v.muted]:null})()")
    def drag(sel, dy, n=0):
        q = pg.locator(sel).nth(n).bounding_box(); x, y = q["x"] + q["width"] / 2, q["y"] + q["height"] / 2; pg.mouse.move(x, y); pg.mouse.down(); pg.mouse.move(x, y + dy / 2, steps=3); pg.mouse.move(x, y + dy, steps=3); time.sleep(.15); said = pg.locator(".tml-said").inner_text(); pg.mouse.up(); time.sleep(.8); return said
    side = lambda n: pg.locator(".nle-side").get_by_role("tab", name=n, exact=True).click()
    pg.goto("http://localhost:4173/"); time.sleep(1.5); pg.get_by_role("tab", name="Video", exact=True).click(); pg.get_by_role("tab", name="Timeline").click(); time.sleep(.5)
    pg.get_by_role("button", name="Open a video…").click(); pg.wait_for_selector(".tml-picture .tml-item", timeout=9000); time.sleep(1.5)
    dur = media("/v/sermon.mp4")["info"]["duration"]; C = box(".tml-corner"); left = C["x"] + C["width"]; r = box(".tml-picture .tml-item"); pps = (r["x"] + r["width"] - left + 1) / dur
    go = lambda t: (pg.mouse.click(left + t * pps, box(".tml-ruler")["y"] + 10), time.sleep(.4))
    pg.get_by_role("button", name=re.compile("Cutting tool")).click(); row = box(".tml-sound .tml-item")
    for t in (8, 16): pg.mouse.click(left + t * pps, row["y"] + 6); time.sleep(.3)
    pg.keyboard.press("v"); time.sleep(.8); ok("cutting on the sound cuts the clip", pg.locator(".tml-picture .tml-item").count() == 3 == pg.locator(".tml-sound .tml-item").count())
    # one clip
    ok("nothing changed yet", vols() == [100, 100, 100], vols())
    said = drag(".tml-sound .tml-vol", 12, 1); v = vols(); ok("pulled down: only that clip", 40 <= v[1] <= 70 and v[0] == v[2] == 100, (v, said)); ok("says how loud while pulling", f"{v[1]}%" in said and "dB" in said, said)
    ok("the volume of the clip is in the toolbar", pg.locator(".tml-loud output").inner_text().startswith(f"{v[1]}%"), pg.locator(".tml-loud output").inner_text()); shot(1)
    go(9); pg.keyboard.press("Space"); time.sleep(1); h = heard(); ok("heard at once while playing", h and abs(h[0] - v[1] / 100) < .011 and not h[1], h)
    pg.locator(".tml-sound .tml-item").nth(1).click(position={"x": 6, "y": 6}); pg.get_by_label("Volume of this clip").fill("30"); time.sleep(.4); h = heard(); ok("the slider changes it during playing", h and abs(h[0] - .3) < .011, h); pg.keyboard.press("Space"); time.sleep(.3)
    for _ in range(3): pg.keyboard.press("[")
    time.sleep(.7); ok("[ takes a decibel off", vols()[1] in (21, 20, 22), vols()); pg.keyboard.press("]"); time.sleep(.7); ok("] puts one on", 23 <= vols()[1] <= 25, vols())
    # louder than recorded: the others go down in the player, so the balance is right
    drag(".tml-sound .tml-vol", -14, 1); v = vols(); 
    pg.get_by_label("Volume of this clip").fill("200"); time.sleep(.6); go(2); pg.keyboard.press("Space"); time.sleep(.8); a = heard(); pg.keyboard.press("Space"); go(10); pg.keyboard.press("Space"); time.sleep(.8); c = heard(); pg.keyboard.press("Space"); ok("a clip at 200% sounds twice as loud as the others", a and c and abs(a[0] - .5) < .011 and abs(c[0] - 1) < .011, (a, c))
    # all clips, undo, silence
    pg.locator(".tml-sound .tml-item").nth(0).click(position={"x": 6, "y": 6}); pg.get_by_label("Volume of this clip").fill("50"); pg.get_by_role("button", name="Same on all clips").click(); time.sleep(.8); ok("same on all clips", vols() == [50, 50, 50], vols())
    pg.keyboard.press("Control+z"); time.sleep(.8); ok("undo brings them back", vols()[1:] == [200, 100], vols()); pg.get_by_role("button", name="Silence it").count()
    pg.locator(".tml-sound .tml-item").nth(2).click(position={"x": 6, "y": 6}); pg.get_by_role("button", name="Silence it").click(); time.sleep(.7); ok("silenced", vols()[2] == 0 and pg.locator(".tml-sound .tml-item.silent").count() == 1, vols()); shot(2)
    # music and the whole tracks
    side("Sound"); pg.get_by_label("Volume of Voice, A1").fill("50"); time.sleep(.6); ok("the whole track", plan()["o"]["a1"] == 50); go(2); pg.keyboard.press("Space"); time.sleep(.8); h = heard(); pg.keyboard.press("Space"); ok("and it is heard", h and abs(h[0] - .25) < .011 or abs(h[0] - .125) < .03, h); shot(3)
    pg.get_by_role("button", name="Add files…").click(); time.sleep(1.2); pg.locator(".pj-list li", has_text="music").dblclick(); time.sleep(.6)
    # ---- the window
    pg.keyboard.press("Control+e"); time.sleep(.5); W = pg.locator(".xw"); ok("Ctrl+E opens the window", W.count() == 1); shot(4)
    pick = lambda n, v: W.get_by_label(n, exact=True).select_option(label=v) if isinstance(v, str) else W.get_by_label(n, exact=True).select_option(index=v)
    foot = lambda: W.locator(".xw-foot dl").inner_text().replace("\n", " ")
    def out(i, check):
        """Press Export, make the file with the engine, and look at it."""
        SEEN.pop("job_autocut", None); W.get_by_role("button", name="Export", exact=True).click(); time.sleep(1); j = SEEN["job_autocut"]; ok(f"{i}: window closes", pg.locator(".xw").count() == 0)
        f = f"{DIR}/{i}.{ {'prores':'mov','prores_hq':'mov'}.get(j['spec']['deliver']['format'], {'h264':'mp4','hevc':'mp4'}.get(j['spec']['deliver']['format'], j['spec']['deliver']['format'])) }"
        s = {**j["spec"], "tall": j["shape"]["tall"] and not j["shape"]["wide"]}; cutrun("json", "render", tmp({"scene": j["scene"], "spec": s}), f, FONTS); st, d, size = probe(f); ok(f"{i}: {os.path.basename(f)}, {size // 1000} kB", check(st, d, j), ({k: (x["codec_name"], x.get("width"), x.get("height"), x.get("r_frame_rate"), x.get("sample_rate"), x.get("channels")) for k, x in st.items()}, d)); return f, j, size
    pick("Preset", "Sound only, MP3"); time.sleep(.2); ok("nothing about the picture for sound", W.get_by_label("Frame rate").count() == 0 and ".mp3" in W.inner_text()); shot(5); say = foot()
    f, j, size = out("a", lambda st, d, j: list(st) == ["audio"] and st["audio"]["codec_name"] == "mp3" and abs(d - dur) < .2); mb = float(re.search(r"about ([\d.]+) MB", say).group(1)); ok("the size it said", .75 < mb * 1e6 / size < 1.3, (say, size))
    loud_ = [level(f, t, 5) for t in (1.5, 9.5, 20)]; ok("clip 1 is much quieter than clip 2, and clip 3 is silent", loud_[1] - loud_[0] > 8 and loud_[2] < -80, loud_)
    pg.keyboard.press("Control+e"); time.sleep(.4); ok("remembers the last choices", W.get_by_label("Preset").input_value() == "Sound only, MP3")
    W.get_by_role("button", name="Video and sound").click(); pick("Size", 4); pick("Frame rate", "30 fps"); pick("Quality", "Small file"); W.get_by_role("button", name="Only a part").click(); W.get_by_label("From").fill("0:06"); W.get_by_label("To", exact=True).fill("0:12.5"); W.get_by_label("File name").fill("My clip"); shot(6)
    f, j, _ = out("b", lambda st, d, j: (st["video"]["height"], st["video"]["r_frame_rate"], st["audio"]["codec_name"]) == (720, "30/1", "aac") and abs(d - 6.5) < .1); ok("named and only that part", j["name"] == "My clip" and [round(c["end"] - c["start"], 1) for c in j["spec"]["cuts"]] == [2.0, 4.5], [j["name"]] + j["spec"]["cuts"])
    x, y = level(f, .3, 1.4), level(f, 2.4, 3.8); src_ = V + "/sermon.mp4"; ok("the volume is in the file: second part louder", y > x + 5, (x, y))
    pg.keyboard.press("Control+e"); time.sleep(.4); W.get_by_role("button", name="Only a part").click(); W.get_by_label("From").fill("abc"); ok("a wrong time is said", W.get_by_role("button", name="Export", exact=True).is_disabled() and "Write times" in W.inner_text()); W.get_by_label("From").fill("0:01"); W.get_by_label("To", exact=True).fill("0:03")
    pick("Preset", "Reels, TikTok, Shorts (tall)"); W.get_by_role("button", name="Video only").click(); pick("Format", "MP4, H.265 (smaller file, newer devices)"); pick("Quality", "Choose the bitrate"); W.get_by_label("Bitrate").fill("3")
    W.get_by_role("button", name="Save as a preset…").click(); W.get_by_label("Name of the preset").fill("Status"); pg.keyboard.press("Enter"); time.sleep(.3); ok("own preset kept, window still open", W.count() == 1 and W.get_by_label("Preset").input_value() == "Status"); shot(7)
    out("c", lambda st, d, j: list(st) == ["video"] and (st["video"]["codec_name"], st["video"]["width"], st["video"]["height"]) == ("hevc", 1080, 1920) and abs(d - 2) < .1)
    pg.keyboard.press("Control+e"); time.sleep(.4); pg.keyboard.press("Escape"); time.sleep(.3); ok("Escape closes it", W.count() == 0)
    # ---- how far it is
    emit = lambda j: pg.evaluate("(j)=>window.HEAR.job.forEach(h=>window['_'+h]({event:'job',id:1,payload:j}))", {"id": 9, "kind": "autocut", "title": "Video – Sunday", "message": "Making the video", "outputs": [], "started": 1, "state": "running", "progress": 0, **j})
    emit({}); time.sleep(.3); ok("0% at once", "Exporting 0%" in pg.locator(".jobs-btn").inner_text())
    for i in range(1, 12): emit({"progress": .3 + i * .012}); time.sleep(1)
    t = pg.locator(".jobs").inner_text(); ok("percentage and time left", "43%" in t and "Exporting 43%" in t and "minute left" in t.lower() and "Making the video" in t, t); shot(8)
    emit({"progress": .9999}); time.sleep(.2); ok("never 100% before it is there", "99%" in pg.locator(".jobs-btn").inner_text()); emit({"state": "done", "progress": 1, "outputs": ["/x/Sunday.mp4"], "message": None}); time.sleep(.3); ok("done", "Saved Sunday.mp4" in pg.locator(".jobs").inner_text())
    emit({"id": 10, "title": "Video – Wedding", "progress": .97}); emit({"id": 10, "title": "Video – Wedding", "state": "failed", "progress": .97, "again": True, "message": "The drive you are saving to is full. What was made so far is kept."}); time.sleep(.3); SEEN.pop("job_again", None); pg.locator(".job.failed").get_by_role("button", name="Try again").click(); time.sleep(.5); ok("a failed one says why, and can be tried again", SEEN.get("job_again") == {"id": 10} and pg.locator(".job.failed").count() == 0, SEEN.get("job_again"))
    # ---- the Edit tab
    pg.get_by_role("tab", name="Edit", exact=True).click(); time.sleep(.4); pg.locator("button:visible", has_text=re.compile("Add videos")).first.click(); time.sleep(1.5)
    pg.locator("#e-vol").fill("40"); time.sleep(.5); ok("Edit: the clip plays lower", abs(pg.evaluate("document.querySelector('.edit-player video').volume") - .4) < .01); shot(10)
    pg.keyboard.press("Control+e"); time.sleep(.4); pick("Preset", "Same as my video, high quality"); W.get_by_role("button", name="Only a part").click(); W.get_by_label("From").fill("2"); W.get_by_label("To", exact=True).fill("5"); shot(11); W.get_by_role("button", name="Export", exact=True).click(); time.sleep(.6); j = SEEN["job_edit_export"]
    ok("Edit: part, volume and settings reach the engine", j["clips"][0]["keep"] == [{"start": 2, "end": 5}] and j["clips"][0]["vol"] == .4 and j["deliver"]["format"] == "h264" and j["dest"].endswith("_edit.mp4"), j); pg.get_by_role("tab", name="Timeline").click(); time.sleep(.6)
    # the smallest window the app allows
    pg.set_viewport_size({"width": 980, "height": 640}); pg.keyboard.press("Control+e"); time.sleep(.5); q = box(".xw"); e = W.get_by_role("button", name="Export", exact=True).bounding_box(); ok("fits the smallest window", q["y"] >= 0 and q["y"] + q["height"] <= 640 and e["y"] + e["height"] <= 640 and pg.evaluate("[...document.querySelectorAll('.xw *')].every(x=>x.scrollWidth<=x.clientWidth+1||getComputedStyle(x).overflowX!=='visible'||x.clientWidth===0||x.tagName==='SELECT')"), q); shot(9)
    ok("no page errors", not [e for e in errs if "abort" not in e.lower()], errs[:4]); b.close()
sys.exit(0 if all(checks) else 1)
