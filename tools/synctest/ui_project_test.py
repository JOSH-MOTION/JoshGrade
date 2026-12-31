"""Projects: new, save, open, previous projects, the question before unsaved work makes room, a
project opened from outside, photos and captions going with their project. The files are a stand-in
here (src-tauri/src/project.rs has its own tests). Env as ui_timeline_test.py."""
import os
src3 = open(os.path.join(os.path.dirname(os.path.abspath(__file__)), "ui_timeline_test.py")).read()
exec(src3[src3.index("import os"):src3.index("\nwith sync_playwright()")])
eng0 = engine; DISK, ASIDE, CAT, ASKED, FAIL = {}, {}, {"json": None}, {"path": None}, {"write": False}
HOME = "/Users/me/Documents/JoshGrade Projects"
def engine(cmd, args):
    global WORK
    a = json.loads(args or "{}")
    if cmd == "project_asked": p, ASKED["path"] = ASKED["path"], None; return json.dumps(p)
    if cmd == "project_home": return json.dumps(HOME)
    if cmd == "project_read":
        t = DISK.get(a["path"]) or ASIDE.get(a["path"])
        if not t: raise Exception("isn't there any more")
        return json.dumps(t)
    if cmd == "project_write":
        if FAIL["write"]: raise Exception("disk full")
        json.loads(a["json"]); DISK[a["path"]] = a["json"]; return "null"
    if cmd == "project_aside": ASIDE[f"/aside/{len(ASIDE):03d} {a['name']}.joshgrade"] = a["json"]; return "null"
    if cmd == "project_list": return json.dumps([{"path": p, "name": p.split("/")[-1][:-10], "when": 1767100000000 + i, "aside": False} for i, p in enumerate(DISK)] + [{"path": p, "name": p.split(" ", 1)[1][:-10], "when": 1767100000000, "aside": True} for p in ASIDE])
    if cmd == "project_swap":
        keep = {k: v for k, v in WORK.items() if k == "layout"}; WORK.clear(); WORK.update(keep); WORK.update(a["parts"]); return "null"
    if cmd == "catalog_load": return json.dumps(CAT["json"])
    if cmd == "catalog_save": CAT["json"] = a["json"]; return "null"
    if cmd == "collect_photos": return json.dumps({"photos": [p for p in a["paths"] if p.lower().endswith((".cr3", ".jpg"))], "skipped": []})
    return eng0(cmd, args)
MOCK = MOCK.replace("['job_caption_clear',", "['project_asked','project_home','project_read','project_write','project_aside','project_list','project_swap','catalog_load','catalog_save','collect_photos','job_caption_clear',", 1)
MOCK = MOCK.replace("if(cmd==='plugin:dialog|save') return args.options.defaultPath;", "if(cmd==='plugin:dialog|save'){window.saveBox=args.options;return window.saveAs===undefined?args.options.defaultPath:window.saveAs;}", 1)
MOCK = re.sub(r"(if ?\(cmd ?===? ?'plugin:dialog\|open'\))", r"if(cmd==='plugin:dialog|open'&&(args.options.filters||[]).some(f=>f.extensions.includes('joshgrade'))) return window.openAs??null; if(['preview','gpu_base','grade_lut','thumbnail','look_thumbs'].includes(cmd)) throw 'no picture here'; \1", MOCK, count=1)
assert "window.openAs" in MOCK
with sync_playwright() as p:
    b = getattr(p, ENGINE).launch(); cx = b.new_context(viewport={"width": 1440, "height": 860}); pg = cx.new_page()
    time.sleep = lambda s: pg.wait_for_timeout(s * 1000)
    errs = []; pg.on("pageerror", lambda e: errs.append(str(e))); pg.expose_function("engine", engine); pg.add_init_script(MOCK)
    side = lambda n: (pg.get_by_role("tab", name=n, exact=True).click(), time.sleep(.6))
    add = lambda: (pg.locator("button:visible", has_text=re.compile("Add videos")).first.click(), time.sleep(1.5))
    menu = lambda item=None: (pg.locator(".file-btn:visible").click(), time.sleep(.4), item and pg.locator(".file-menu").get_by_role("menuitem", name=item).first.click(), time.sleep(.5))
    name = lambda: pg.locator(".file-name:visible > span").inner_text(); dot = lambda: pg.locator(".file-name:visible i").count() == 1
    asked = lambda: pg.locator(".ask-save").count() == 1; answer = lambda t: (pg.locator(".ask-save").get_by_role("button", name=t, exact=True).click(), time.sleep(.6))
    drawn = lambda: (pg.wait_for_selector(".titlebar:visible", timeout=9000), time.sleep(1.6))
    note = lambda: pg.locator(".saved-note").inner_text() if pg.locator(".saved-note").count() else ""
    n = lambda row: pg.locator(f".tml-{row}:visible .tml-item").count()
    pg.goto("http://localhost:4173/"); drawn()
    ok("starts untitled and clean", name() == "Untitled project" and not dot())
    # nothing to lose: no question
    side("Video"); side("Auto captions"); ok("walking around is not a change", not dot()); pg.keyboard.press("Control+n"); time.sleep(.3); q = asked(); drawn(); ok("empty: new project without a question", not q and pg.get_by_role("tab", name="Auto captions").get_attribute("aria-selected") == "true")
    # some work
    add(); pg.get_by_role("button", name="Generate captions").first.click(); pg.wait_for_selector(".tml-captions .tml-item", timeout=20000); time.sleep(1.5)
    ok("work without a name shows as not saved", dot()); first = pg.locator(".cue textarea").first; first.fill("Hello Accra"); time.sleep(1.2)
    pg.get_by_role("button", name="Keep editing in the Timeline").click(); pg.wait_for_selector(".tml-picture .tml-item", timeout=9000); time.sleep(1.5); cues = n("captions")
    pg.keyboard.press("Control+n"); time.sleep(.6); ok("unsaved work: asks first", asked()); pg.screenshot(path=OUT + "/p1.png")
    pg.keyboard.press("Escape"); time.sleep(.4); ok("Escape: nothing happens", not asked() and n("captions") == cues and not ASIDE)
    # the save window closed without choosing
    pg.evaluate("window.saveAs=null"); pg.keyboard.press("Control+n"); time.sleep(.5); answer("Save"); ok("save window closed: stays where it was", n("captions") == cues and not DISK and not asked()); pg.evaluate("window.saveAs=undefined")
    pg.evaluate(f"window.saveAs='{HOME}/Sunday service'"); pg.keyboard.press("Control+s"); time.sleep(1)
    ok("Ctrl+S gives it a file", list(DISK) == [HOME + "/Sunday service.joshgrade"] and "Sunday service" in note(), (list(DISK), note())); ok("its name is on top, and saved", name() == "Sunday service" and not dot(), name())
    j = json.loads(DISK[HOME + "/Sunday service.joshgrade"]); ok("the file has the work in it", j["app"] == "JoshGrade" and j["parts"]["timeline"]["open"]["scene"] and "Hello" in json.dumps(j["parts"]["captions"]), list(j["parts"]))
    r = pg.locator(".tml-ruler").bounding_box(); c = pg.locator(".tml-corner").first.bounding_box(); pg.mouse.click(c["x"] + c["width"] + 260, r["y"] + 10); time.sleep(1.2); ok("moving the playhead is not a change", not dot())
    pg.get_by_role("button", name="Split here").click(); time.sleep(1.2); ok("a cut is", dot()); cuts = n("picture")
    pg.keyboard.press("Control+z"); time.sleep(1.2); pg.keyboard.press("Control+n"); time.sleep(.8); back = not asked(); drawn()
    ok("undone again: no question, and a new empty project", back and name() == "Untitled project" and not dot() and pg.locator(".tml-picture:visible .tml-item").count() == 0, (back, name(), n("picture")))
    # second project, with photos
    side("Photos"); CAT0 = json.loads(CAT["json"] or "{}"); ok("no photos came along", not CAT0.get("photos"))
    pg.evaluate("window.openAs=null"); side("Video"); side("Edit"); add(); time.sleep(1); ok("second project has work", dot())
    FAIL["write"] = True; pg.evaluate("window.saveAs=undefined"); pg.keyboard.press("Control+s"); time.sleep(.9); ok("a failed save says so, and it is still unsaved", "disk full" in note() and dot() and name() == "Untitled project", note()); FAIL["write"] = False
    # open the first from the File menu
    menu(); m = pg.locator(".file-menu").inner_text(); pg.screenshot(path=OUT + "/p2.png"); ok("File shows previous projects", "Sunday service" in m and "Previous projects" in m, m.replace("\n", " | ")); pg.locator(".file-menu").get_by_role("menuitem", name="Sunday service").click(); time.sleep(.6)
    ok("asks about the second one", asked()); answer("Don't save"); said = ""
    for _ in range(30): time.sleep(.1); said = said or (note() if "Opened" in note() else "")
    drawn()
    ok("first project is back", name() == "Sunday service" and not dot() and n("captions") == cues and n("picture") == cuts - 1, (name(), n("captions"), cues, n("picture"), cuts)); ok("and said so", "Sunday service" in said, said)
    side("Auto captions"); time.sleep(1); ok("with its corrected captions", "Hello" in pg.locator(".cue textarea").first.input_value())
    side("Edit"); ok("nothing of the second one is in it", pg.locator(".edit-player video").count() == 0 or not pg.evaluate("document.querySelector('.edit-player video')?.getAttribute('src')"))
    # the one left without saving
    menu(); ok("the unsaved one was kept", "Left without saving" in pg.locator(".file-menu").inner_text() and len(ASIDE) == 1, list(ASIDE)); pg.locator(".file-menu").get_by_role("menuitem").last.click(); time.sleep(.4); ok("no question: the first is saved", not asked()); drawn(); side("Edit"); ok("it opens again, as unsaved", dot() and pg.locator(".edit-player video").count() == 1, name())
    # saved from the question, then the other opens
    pg.evaluate(f"window.saveAs='{HOME}/Clips.joshgrade'"); pg.evaluate(f"window.openAs='{HOME}/Sunday service.joshgrade'"); pg.keyboard.press("Control+o"); time.sleep(.6); ok("Ctrl+O asks too", asked()); answer("Save"); drawn(); ok("saved, then the chosen one opened", HOME + "/Clips.joshgrade" in DISK and name() == "Sunday service", (list(DISK), name()))
    # photos belong to their project
    side("Photos"); CAT["json"] = json.dumps({**json.loads(CAT["json"]), "photos": ["/p/A.CR3", "/p/B.CR3"], "settings": {"/p/A.CR3": {"exposure": 1}, "/old/Z.CR3": {"exposure": 2}}}); pg.goto("http://localhost:4173/"); drawn(); ok("photos in the list count as a change", dot() and pg.locator(".strip li").count() == 2); pg.keyboard.press("Control+s"); time.sleep(1)
    j = json.loads(DISK[HOME + "/Sunday service.joshgrade"])["parts"]["photos"]; ok("photos and their edits saved, not other projects'", j["photos"] == ["/p/A.CR3", "/p/B.CR3"] and list(j["settings"]) == ["/p/A.CR3"], j)
    pg.keyboard.press("Control+n"); time.sleep(.4); q = asked(); drawn(); ok("new project: no photos, old edits kept in the app", not q and pg.locator(".strip li").count() == 0 and "/old/Z.CR3" in json.loads(CAT["json"])["settings"], json.loads(CAT["json"])["photos"])
    # double-clicked in Documents
    ASKED["path"] = HOME + "/Sunday service.joshgrade"; pg.goto("http://localhost:4173/"); time.sleep(1); drawn(); ok("opened from outside", name() == "Sunday service" and not dot() and pg.locator(".strip li").count() == 2, name())
    del DISK[HOME + "/Clips.joshgrade"]; pg.evaluate(f"window.openAs='{HOME}/Clips.joshgrade'"); pg.keyboard.press("Control+o"); time.sleep(1); ok("a project that is gone: says so, nothing lost", "isn't there" in note() and name() == "Sunday service", note())
    pg.set_viewport_size({"width": 980, "height": 700}); side("Video"); time.sleep(.5); ok("fits the smallest window", pg.evaluate("(()=>{const t=[...document.querySelectorAll('.titlebar')].find(e=>e.offsetWidth);const k=[...t.children].map(e=>e.getBoundingClientRect());return t.scrollWidth<=t.clientWidth+1&&k.every((r,i)=>!i||r.left>=k[i-1].right-1)})()")); pg.screenshot(path=OUT + "/p3.png")
    ok("no page errors", not errs, errs[:3]); b.close()
sys.exit(0 if all(checks) else 1)
