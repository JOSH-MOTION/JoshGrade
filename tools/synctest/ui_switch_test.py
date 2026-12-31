"""Going back and forth between projects many times, each with its own photos, video, cuts and
captions: each comes back exactly as it was left, with nothing of the others. And a project file
that 0.7.0 really made (tools/synctest/old) opens in this version. Env as ui_timeline_test.py."""
import os
HERE_ = os.path.dirname(os.path.abspath(__file__))
src6 = open(os.path.join(HERE_, "ui_project_test.py")).read()
exec(src6[src6.index("import os"):src6.index("\nwith sync_playwright()")])
import copy
OLD = {f: open(os.path.join(HERE_, "old", f)).read() for f in sorted(os.listdir(os.path.join(HERE_, "old")))}
eng6 = engine
def engine(cmd, args):
    r = eng6(cmd, args)
    return r.replace(V + "/", "/v/") if cmd == "cut_open_videos" else r
with sync_playwright() as p:
    b = getattr(p, ENGINE).launch(); cx = b.new_context(viewport={"width": 1440, "height": 860}); pg = cx.new_page()
    time.sleep = lambda s: pg.wait_for_timeout(s * 1000)
    errs = []; pg.on("pageerror", lambda e: errs.append(str(e))); pg.expose_function("engine", engine); pg.add_init_script(MOCK)
    drawn = lambda: (pg.wait_for_selector(".titlebar:visible", timeout=9000), time.sleep(1.7)); dot = lambda: pg.locator(".file-name:visible i").count() == 1
    name = lambda: pg.locator(".file-name:visible > span").inner_text(); n = lambda row: pg.locator(f".tml-{row}:visible .tml-item").count()
    def open_(f): pg.evaluate(f"window.openAs={json.dumps(f)}"); pg.keyboard.press("Control+o"); time.sleep(.5)
    def show():
        if not pg.get_by_role("tab", name="Timeline").count(): pg.get_by_role("tab", name="Video", exact=True).click(); time.sleep(.5)
        if pg.get_by_role("tab", name="Timeline").get_attribute("aria-selected") != "true": pg.get_by_role("tab", name="Timeline").click(); time.sleep(1.2)
    # ---- made by earlier versions
    pg.goto("http://localhost:4173/"); drawn()
    for f, text in OLD.items():
        path = f"{HOME}/from {f}"; DISK[path] = text; was = json.loads(text)["parts"]; open_(path); drawn()
        show()
        ok(f"{f} opens, clean", name() == f"from {f[:-10]}" and not dot(), (name(), dot())); cuts = was["timeline"]["plan"]["cuts"]
        ok("its cuts, names and captions are there", n("picture") == n("sound") == len(cuts) and n("names") == len(was["timeline"].get("lowers") or []) and n("captions") > 0, (n("picture"), n("names"), n("captions")))
        SEEN.pop("job_autocut", None); pg.keyboard.press("Control+e"); time.sleep(.5); pg.locator(".xw").get_by_role("button", name="Export", exact=True).click(); time.sleep(1); s = SEEN["job_autocut"]["spec"]
        ok("it exports as before: every volume as recorded", s["levels"] == [1, 1] and all(not any(o["k"] == "vol" for o in c["ops"]) for c in s["cuts"]), s["levels"]); ok("photos too", json.loads(CAT["json"])["photos"] == was["photos"]["photos"])
        pg.keyboard.press("Control+s"); time.sleep(1); again = json.loads(DISK[path])["parts"]; ok("saved again: nothing lost", again["timeline"]["plan"]["cuts"] == cuts and again["captions"].keys() == was["captions"].keys() and again["photos"]["photos"] == was["photos"]["photos"])
    # ---- three projects, back and forth
    base = json.loads(OLD["0.7.0.joshgrade"]); key = next(iter(base["parts"]["captions"])); want = {}
    for i, who in enumerate(("Ama", "Kofi", "Esi")):
        q = copy.deepcopy(base); t = q["parts"]["timeline"]; end = t["plan"]["cuts"][-1]["end"]; t["plan"]["cuts"] = [{"start": k * end / (i + 2), "end": (k + 1) * end / (i + 2), "camera": 0} for k in range(i + 2)]; t["lowers"] = []
        q["parts"]["photos"] = {"photos": [f"/p/{who}{k}.CR3" for k in range(i + 1)], "selected": None, "settings": {f"/p/{who}0.CR3": {"look": "natural", "strength": round(.3 + i / 10, 2)}}, "marks": {f"/p/{who}0.CR3": {"r": i + 1, "f": 0}}, "snapshots": {}}
        for w in t["words"][:1]: w["text"] = w["word"] = who if "word" in w else who
        DISK[f"{HOME}/{who}.joshgrade"] = json.dumps(q); want[who] = {"cuts": i + 2, "photos": q["parts"]["photos"]["photos"], "stars": i + 1, "strength": round(.3 + i / 10, 2)}
    bad = []; order = ["Ama", "Kofi", "Esi", "Kofi", "Ama", "Esi", "Ama", "Kofi", "Esi", "Kofi", "Esi", "Ama"]
    for turn, who in enumerate(order):
        open_(f"{HOME}/{who}.joshgrade")
        if pg.locator(".ask-save").count(): bad.append((turn, "asked although saved")); pg.locator(".ask-save").get_by_role("button", name="Don't save").click()
        drawn(); show(); w = want[who]; c = json.loads(CAT["json"]); t = json.loads(WORK["timeline"]); first = f"/p/{who}0.CR3"
        got = {"name": name(), "clean": not dot(), "cuts": n("picture"), "photos": c["photos"], "stars": c["marks"][first]["r"], "strength": c["settings"][first]["strength"], "word": t["words"][0]["text"], "saved cuts": len(t["plan"]["cuts"])}
        if got != {"name": who, "clean": True, "cuts": w["cuts"], "photos": w["photos"], "stars": w["stars"], "strength": w["strength"], "word": who, "saved cuts": w["cuts"]}: bad.append((turn, who, got, w))
        if turn % 3 == 0:  # a change, saved, before going on
            it = pg.locator(".tml-sound:visible .tml-item").first.bounding_box(); pg.get_by_role("button", name=re.compile("Cutting tool")).click(); pg.mouse.click(it["x"] + it["width"] * (.3 + turn / 40), it["y"] + 6); time.sleep(.3); pg.keyboard.press("v"); time.sleep(.8); w["cuts"] += 1
            if not dot(): bad.append((turn, "a cut isn't seen as a change"))
            pg.keyboard.press("Control+s"); time.sleep(1); bad += [(turn, "not saved")] if dot() else []
    ok("12 times back and forth between 3 projects", not bad, bad[:3]); ok("nothing went to 'left without saving'", not ASIDE, list(ASIDE))
    for who, w in want.items(): j = json.loads(DISK[f"{HOME}/{who}.joshgrade"])["parts"]; ok(f"{who}'s file holds only {who}'s work", len(j["timeline"]["plan"]["cuts"]) == w["cuts"] and not [o for o in want if o != who and f"/p/{o}" in json.dumps(j)])
    ok("no page errors", not [e for e in errs if "abort" not in e.lower()], errs[:4]); b.close()
sys.exit(0 if all(checks) else 1)
