"""Flat log footage: what the camera wrote is used by itself, another log can be chosen for a whole
camera, everything that shows the video is made again, and the choice is kept with the project.
The curves themselves: crates/media-core/src/log.rs and log_test.py. Env as ui_timeline_test.py."""
import os
src7 = open(os.path.join(os.path.dirname(os.path.abspath(__file__)), "ui_project_test.py")).read()
exec(src7[src7.index("import os"):src7.index("\nwith sync_playwright()")])
eng7 = engine; TOLD = {}; LOGS = []; ASKED7 = []
KINDS7 = [{"id": "clog3-cinema", "name": "C-Log3, Cinema Gamut", "maker": "Canon"}, {"id": "clog3-709", "name": "C-Log3, BT.709", "maker": "Canon"}, {"id": "slog3-cine", "name": "S-Log3, S-Gamut3.Cine", "maker": "Sony"}]
def engine(cmd, args):
    a = json.loads(args or "{}")
    if cmd == "video_log_list": return json.dumps(KINDS7)
    if cmd == "video_log_said": return json.dumps({p: TOLD[p] for p in a["paths"] if p in TOLD})
    if cmd == "video_logs": LOGS.append(a["files"]); return "null"
    if cmd == "preview_source": ASKED7.append(a["path"]); return json.dumps({"src": a["path"], "reason": None})
    r = eng7(cmd, args); return r.replace(V + "/", "/v/") if cmd == "cut_open_videos" else r
MOCK = MOCK.replace("['project_asked',", "['video_log_list','video_log_said','video_logs','preview_source','project_asked',", 1); MOCK = re.sub(r"if\(cmd==='preview_source'\) return \{[^}]*\};", "", MOCK)
with sync_playwright() as p:
    b = getattr(p, ENGINE).launch(); cx = b.new_context(viewport={"width": 1440, "height": 860}); pg = cx.new_page()
    time.sleep = lambda s: pg.wait_for_timeout(s * 1000)
    errs = []; pg.on("pageerror", lambda e: errs.append(str(e))); pg.expose_function("engine", engine); pg.add_init_script(MOCK)
    drawn = lambda: (pg.wait_for_selector(".titlebar:visible", timeout=9000), time.sleep(1.8)); dot = lambda: pg.locator(".file-name:visible i").count() == 1
    side = lambda n: (pg.locator(".nle-side").get_by_role("tab", name=n, exact=True).click(), time.sleep(.5)); S = lambda: pg.locator("select[aria-label='Filmed in']:visible"); says = lambda: S().evaluate("(s)=>s.selectedOptions[0].text")
    pg.goto("http://localhost:4173/"); drawn(); pg.get_by_role("tab", name="Video", exact=True).click(); pg.get_by_role("tab", name="Timeline").click(); time.sleep(.5); pg.get_by_role("button", name="Open a video…").click(); pg.wait_for_selector(".tml-picture .tml-item", timeout=9000); time.sleep(1.5)
    side("Colour"); ok("a normal video", says() == "Normal colour" and "flat and grey" in pg.locator(".nle-side").inner_text(), says()); path = json.loads(WORK["timeline"])["open"]["scene"]["sources"][0]["path"]
    pg.evaluate(f"window.saveAs='{HOME}/Log'"); pg.keyboard.press("Control+s"); time.sleep(1); ok("saved", not dot()); n = len(ASKED7); S().select_option("slog3-cine"); time.sleep(1.2)
    ok("chosen: the engine knows, and the light copy is made again", LOGS[-1] == {path: "slog3-cine"} and path in ASKED7[n:], (LOGS[-1:], ASKED7[n:])); ok("it is a change of the project", dot()); pg.screenshot(path=OUT + "/log1.png")
    pg.keyboard.press("Control+s"); time.sleep(1); ok("kept in the project", json.loads(DISK[HOME + "/Log.joshgrade"])["parts"]["video"]["filmed"] == {path: "slog3-cine"} and not dot())
    LOGS.clear(); pg.reload(); drawn(); ok("known again before anything is shown", LOGS[:1] == [{path: "slog3-cine"}], LOGS); side("Colour"); ok("and still chosen", says().startswith("S-Log3") and not dot(), says())
    TOLD[path] = "clog3-cinema"; S().select_option("auto"); time.sleep(.6); ok("back to what the camera says", LOGS[-1] == {}); pg.keyboard.press("Control+s"); time.sleep(.8); pg.reload(); drawn(); side("Colour"); ok("the camera wrote C-Log3", "Canon C-Log3" in says() and "already turned" in pg.locator(".nle-side").inner_text(), says())
    S().select_option(""); time.sleep(.6); ok("or not, if the camera is wrong", LOGS[-1] == {path: ""}, LOGS[-1])
    ok("no page errors", not [e for e in errs if "abort" not in e.lower()], errs[:4]); b.close()
sys.exit(0 if all(checks) else 1)
