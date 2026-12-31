"""Files that were moved: the project says so, finds them (by itself, in a folder, one by one),
and every photo edit, cut and caption is still there afterwards. The search itself is tested in
crates/media-core/src/relink.rs; here it is a stand-in. Env as ui_timeline_test.py."""
import os
src6 = open(os.path.join(os.path.dirname(os.path.abspath(__file__)), "ui_project_test.py")).read()
exec(src6[src6.index("import os"):src6.index("\nwith sync_playwright()")])
eng6 = engine; GONE, AT, ASKS = set(), {"auto": {}, "folder": {}}, []
SIZES = {"/v/sermon.mp4": 1000, "/w/sermon.mp4": 1000, "/p/a.CR3": 5, "/p/b.CR3": 6, "/q/a.CR3": 5, "/q/b.CR3": 6}
def engine(cmd, args):
    a = json.loads(args or "{}")
    if cmd == "work_missing": return json.dumps([p for p in a["paths"] if p in GONE])
    if cmd == "media_sizes": return json.dumps({p: SIZES[p] for p in a["paths"] if p in SIZES and p not in GONE})
    if cmd == "media_find":
        ASKS.append(a); m = AT["folder"] if a["folders"] else AT["auto"]
        return json.dumps([{"path": l["path"], "to": m[l["path"]][0] if l["path"] in m else None, "sure": l["path"] in m and m[l["path"]][1] is None, "why": m[l["path"]][1] if l["path"] in m else None} for l in a["lost"]])
    r = eng6(cmd, args.replace('"/w/', '"/v/') if cmd.startswith("cut_") else args)
    return r.replace(V + "/", "/v/") if cmd == "cut_open_videos" else r
MOCK = MOCK.replace("['project_asked',", "['work_missing','media_sizes','media_find','project_asked',", 1).replace("if(cmd==='work_missing') return [];", "", 1)
MOCK = re.sub(r"(if ?\(cmd ?===? ?'plugin:dialog\|open'\))", r"if(cmd==='plugin:dialog|open'&&(args.options.title||'').startsWith('Where')) return window.goTo??null; \1", MOCK, count=1); assert "window.goTo" in MOCK and "return [];  if(cmd==='work_missing')" not in MOCK
with sync_playwright() as p:
    b = getattr(p, ENGINE).launch(); cx = b.new_context(viewport={"width": 1440, "height": 860}); pg = cx.new_page()
    time.sleep = lambda s: pg.wait_for_timeout(s * 1000)
    errs = []; pg.on("pageerror", lambda e: errs.append(str(e))); pg.expose_function("engine", engine); pg.add_init_script(MOCK)
    drawn = lambda: (pg.wait_for_selector(".titlebar:visible", timeout=9000), time.sleep(1.8)); dot = lambda: pg.locator(".file-name:visible i").count() == 1
    bar = lambda: pg.locator(".lost-bar").inner_text() if pg.locator(".lost-bar").count() else ""; W = pg.locator(".modal.lost")
    side = lambda n: (pg.get_by_role("tab", name=n, exact=True).click(), time.sleep(.6))
    # a project with two edited photos, a cut video and its captions
    CAT["json"] = json.dumps({"v": 2, "photos": ["/p/a.CR3", "/p/b.CR3"], "selected": "/p/a.CR3", "settings": {"/p/a.CR3": {"look": "natural", "strength": .7}}, "marks": {"/p/b.CR3": {"r": 5, "f": 1}}, "snapshots": {}})
    pg.goto("http://localhost:4173/"); drawn(); ok("nothing missing: nothing said", bar() == "")
    side("Video"); side("Auto captions"); pg.locator("button:visible", has_text=re.compile("Add videos")).first.click(); time.sleep(1.5); pg.get_by_role("button", name="Generate captions").first.click(); pg.wait_for_selector(".tml-captions .tml-item", timeout=20000); time.sleep(1.2)
    pg.get_by_role("button", name="Keep editing in the Timeline").click(); pg.wait_for_selector(".tml-picture .tml-item", timeout=9000); time.sleep(1.5); cues = pg.locator(".tml-captions:visible .tml-item").count()
    pg.evaluate(f"window.saveAs='{HOME}/Sunday'"); pg.keyboard.press("Control+s"); time.sleep(1.2); j = json.loads(DISK[HOME + "/Sunday.joshgrade"]); ok("the project knows how big its files are", j["sizes"] == {k: SIZES[k] for k in ("/v/sermon.mp4", "/p/a.CR3", "/p/b.CR3")}, j["sizes"])
    # everything moved: not found by itself
    GONE.update(["/v/sermon.mp4", "/p/a.CR3", "/p/b.CR3"]); pg.reload(); drawn(); ok("says what is missing", "3 files" in bar() and not dot(), bar()); ok("asked for them with their sizes", {l["path"]: l.get("size") for l in ASKS[-1]["lost"]} == j["sizes"] and ASKS[-1]["project"].endswith("Sunday.joshgrade"), ASKS[-1]); pg.screenshot(path=OUT + "/m1.png")
    pg.get_by_role("button", name="Find them…").click(); time.sleep(.3); pg.evaluate("window.goTo='/empty'"); W.get_by_role("button", name="Choose the folder or drive…").click(); time.sleep(.5); ok("wrong folder: says so, nothing changes", "None of them" in pg.locator(".saved-note").inner_text() and W.count() == 1)
    AT["folder"] = {"/p/a.CR3": ["/q/a.CR3", None], "/p/b.CR3": ["/q/b.CR3", "size"], "/v/sermon.mp4": ["/w/sermon.mp4", None]}
    W.get_by_role("button", name="Choose the folder or drive…").click(); time.sleep(.6); ok("two found, one in doubt isn't used by itself", W.get_by_role("button", name="Reconnect 2 files").count() == 1 and "another size" in W.inner_text(), W.inner_text()); pg.screenshot(path=OUT + "/m2.png")
    W.get_by_label("Use this one for b.CR3").check(); time.sleep(.2); ok("ticked: all three", "Found all 3" in W.inner_text()); GONE_NOW = set(GONE); W.get_by_role("button", name="Reconnect 3 files").click(); time.sleep(.8); drawn()
    ok("reconnected, still the same project, to be saved", bar() == "" and dot() and pg.locator(".file-name:visible > span").inner_text() == "Sunday", bar())
    c = json.loads(CAT["json"]); t = json.loads(WORK["timeline"]); ok("photo edits and stars moved with them", c["photos"] == ["/q/a.CR3", "/q/b.CR3"] and c["settings"]["/q/a.CR3"]["strength"] == .7 and c["marks"]["/q/b.CR3"]["r"] == 5, c)
    ok("the timeline plays from the new place", t["open"]["scene"]["sources"][0]["path"] == t["open"]["scene"]["sources"][0]["info"]["path"] == "/w/sermon.mp4" and "/v/sermon.mp4" not in json.dumps({k: v for k, v in WORK.items() if k != "project"}), ([(k, v[max(0, v.find("/v/sermon") - 90):][:160]) for k, v in WORK.items() if "/v/sermon" in v], t["open"]["scene"]["sources"][0]["path"], t["open"]["scene"]["sources"][0]["info"]["path"])); ok("captions are still there", pg.locator(".tml-captions:visible .tml-item").count() == cues > 0, cues)
    ok("finished captions kept for the video in its new place", pg.evaluate("Object.keys(localStorage).some(k=>k.includes('/w/sermon.mp4|'))"))
    pg.keyboard.press("Control+s"); time.sleep(1.2); ok("saved with the new places", "/w/sermon.mp4" in DISK[HOME + "/Sunday.joshgrade"] and "/v/sermon.mp4" not in DISK[HOME + "/Sunday.joshgrade"] and not dot())
    # the drive has another name: found without asking
    GONE.clear(); GONE.update(["/w/sermon.mp4"]); AT["auto"] = {"/w/sermon.mp4": ["/v/sermon.mp4", None]}; pg.reload(); drawn(); ok("found by itself", "found it" in bar(), bar()); pg.get_by_role("button", name="Reconnect").click(); time.sleep(.8); drawn(); ok("one press", bar() == "" and "/w/sermon.mp4" not in json.dumps(WORK["timeline"]))
    # the drive is plugged in while the app is open
    pg.keyboard.press("Control+s"); time.sleep(1); AT["auto"] = {}; GONE.clear(); GONE.update(["/v/sermon.mp4"]); pg.reload(); drawn(); ok("missing again", "1 file" in bar()); GONE.clear(); time.sleep(4.2); pg.evaluate("window.dispatchEvent(new Event('focus'))"); time.sleep(.8); ok("notices the drive", "back" in bar(), bar()); pg.get_by_role("button", name="Show them").click(); drawn(); ok("and carries on", bar() == "" and not dot() and pg.locator(".tml-picture:visible .tml-item").count() == 1)
    # one by one, and a photo that was thrown away
    GONE.update(["/q/a.CR3", "/q/b.CR3"]); AT["folder"] = {}; pg.reload(); drawn(); pg.get_by_role("button", name="Find them…").click(); time.sleep(.3); pg.evaluate("window.goTo='/r/a.CR3'"); W.get_by_role("button", name="Choose…").first.click(); time.sleep(.6); ok("chosen by hand", W.get_by_role("button", name="Reconnect 1 file").count() == 1)
    W.get_by_role("button", name="Take the missing photo out of the project").click(); time.sleep(.8); drawn(); c = json.loads(CAT["json"]); ok("the other photo is out, the chosen one in", c["photos"] == ["/r/a.CR3"] and c["settings"]["/r/a.CR3"]["strength"] == .7 and bar() == "", (c["photos"], bar()))
    # from the menu, and another project from another computer
    pg.locator(".file-btn:visible").click(); time.sleep(.3); pg.get_by_role("menuitem", name="Find missing files…").click(); time.sleep(.6); ok("nothing to find", "where it should be" in pg.locator(".saved-note").inner_text())
    ok("no page errors", not [e for e in errs if "abort" not in e.lower()], errs[:4]); b.close()
sys.exit(0 if all(checks) else 1)
