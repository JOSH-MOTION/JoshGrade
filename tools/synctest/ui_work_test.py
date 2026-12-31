"""The work in progress is never lost and playing is light: leaving a tab or the app and coming
back, Cmd/Ctrl+S, colour only when it is asked for, seeks while playing across cuts, players out of
sight empty, and how much work the page does while a video with an hour of captions plays.
Env as ui_timeline_test.py."""
import os
src3 = open(os.path.join(os.path.dirname(os.path.abspath(__file__)), "ui_timeline_test.py")).read()
exec(src3[src3.index("import os"):src3.index("\nwith sync_playwright()")])
W0 = words; COUNT = {}
eng0 = engine
def engine(cmd, args): COUNT[cmd] = COUNT.get(cmd, 0) + 1; return eng0(cmd, args)
MOCK = MOCK.replace("if(cmd==='cut_graded_frame') return null;", "if(cmd==='cut_graded_frame'){window.graded=(window.graded||0)+1;return null;}")
WATCH = """
window.seeks=0; window.long=0; document.addEventListener('seeking',()=>window.seeks++,true);
window.heldMedia=()=>[...document.querySelectorAll('video,audio')].filter(v=>v.getAttribute('src')).length;
"""
with sync_playwright() as p:
    b = getattr(p, ENGINE).launch(); cx = b.new_context(viewport={"width": 1440, "height": 860}); pg = cx.new_page()
    time.sleep = lambda s: pg.wait_for_timeout(s * 1000)
    errs = []; pg.on("pageerror", lambda e: errs.append(str(e)))
    pg.expose_function("engine", engine); pg.add_init_script(MOCK + WATCH)
    side = lambda n: (pg.get_by_role("tab", name=n, exact=True).click(), time.sleep(.6))
    n = lambda row: pg.locator(f".tml-{row}:visible .tml-item").count()
    add = lambda: (pg.locator("button:visible", has_text=re.compile("Add videos")).first.click(), time.sleep(1.5))
    pg.goto("http://localhost:4173/"); time.sleep(1.5); side("Video"); side("Auto captions"); add()
    pg.get_by_role("button", name="Generate captions").first.click(); pg.wait_for_selector(".tml-captions .tml-item", timeout=20000); time.sleep(1)
    pg.get_by_role("button", name="Keep editing in the Timeline").click(); pg.wait_for_selector(".tml-picture .tml-item", timeout=9000); time.sleep(1.5)
    r = pg.locator(".tml-ruler").bounding_box(); c = pg.locator(".tml-corner").first.bounding_box(); left = c["x"] + c["width"]; total = SEEN["cut_levels"]["parts"][0][1]
    pps = (pg.locator(".tml-picture .tml-item").first.bounding_box()["width"] + 1) / total; go = lambda t: (pg.mouse.click(left + t * pps, r["y"] + 10), time.sleep(.5))
    go(9.2); pg.get_by_role("button", name="Split here").click(); go(13.9); pg.get_by_role("button", name="Split here").click(); time.sleep(.4)
    m = pg.locator(".tml-picture .tml-item").nth(1).bounding_box(); pg.mouse.click(m["x"] + m["width"] / 2, m["y"] + 10); pg.get_by_role("button", name="Take out this shot").click(); time.sleep(1)
    row = pg.locator(".tml-names").bounding_box(); pg.mouse.dblclick(left + 40, row["y"] + 12); time.sleep(.3); pg.get_by_label("Name", exact=True).fill("Pastor Smith")
    # leave at once, before any delayed saving could have happened
    want = (n("picture"), n("captions"), n("names")); side("Trailer"); ok("nothing held while out of sight", pg.evaluate("heldMedia()") == 0, pg.evaluate("heldMedia()"))
    side("Timeline"); time.sleep(.6); ok("tab and back: all there", (n("picture"), n("captions"), n("names")) == want and want[0] == 2 and want[2] == 1, want)
    side("Photos"); ok("nothing held in Photos", pg.evaluate("heldMedia()") == 0); side("Video"); time.sleep(.5); ok("Photos and back: all there", (n("picture"), n("captions"), n("names")) == want)
    ok("no colour work until asked", not pg.evaluate("window.graded"), COUNT.get("cut_graded_frame"))
    # Cmd/Ctrl+S
    pg.get_by_label("Name", exact=True).count() or pg.locator(".tml-names .tml-item").first.click()
    pg.get_by_label("Name", exact=True).fill("Prophet Mensah"); pg.keyboard.press("Control+s"); pg.wait_for_selector(".saved-note"); ok("Ctrl+S says Saved, and it is", pg.locator(".saved-note").inner_text().startswith("Saved “") and "Prophet Mensah" in WORK["timeline"], pg.locator(".saved-note").inner_text()); pg.screenshot(path=OUT + "/w1.png")
    ok("S after Ctrl did not split a shot", n("picture") == want[0])
    # play across the cut
    go(5.5); time.sleep(.6); pg.evaluate("seeks=0"); pg.locator(".program .etl-tools").get_by_role("button", name="Play", exact=True).click(); T = []
    for _ in range(35): time.sleep(.2); T.append(pg.evaluate("(()=>{const v=document.querySelector('.ac-frame video.front');return [v.currentTime,v.paused,v.muted]})()"))
    s = pg.evaluate("seeks"); t = [x[0] for x in T]; ok("plays over the cut", t[-1] > 14 and not any(9.4 < x < 13.7 for x in t), [round(x, 1) for x in t[::5]]); ok("no seeking while playing but the one that readies the next shot", s <= 1, s)
    ok("one file, one player for picture and sound", pg.evaluate("!document.querySelector('.ac-frame audio').getAttribute('src')") and not any(x[2] for x in T)); pg.keyboard.press("Escape"); pg.locator(".program .etl-tools").get_by_role("button", name="Pause", exact=True).click(); time.sleep(.5)
    # colour
    side("Colour"); pg.get_by_role("button", name="Auto colour").click(); time.sleep(1); ok("colour once clicked", pg.evaluate("window.graded") >= 1); pg.screenshot(path=OUT + "/w2.png"); pos = pg.evaluate("document.querySelector('.ac-frame video.front').currentTime")
    # Edit tab
    side("Edit"); add(); v = pg.locator(".edit-player video"); ok("edit plays", pg.evaluate("document.querySelector('.edit-player video').readyState") >= 1)
    pg.evaluate("document.querySelector('.edit-player video').currentTime=3"); time.sleep(.4); pg.get_by_role("button", name="Mark start (I)").click(); pg.evaluate("document.querySelector('.edit-player video').currentTime=8"); time.sleep(.4); pg.get_by_role("button", name="Mark end (O)").click(); pg.get_by_role("button", name="Cut this part out").click(); time.sleep(.3); kept = pg.locator(".etl-times").inner_text()
    side("Sync"); side("Edit"); time.sleep(.6); ok("edit kept, and the place in the video", pg.locator(".etl-times").inner_text().split("Clip")[1] == kept.split("Clip")[1] and abs(pg.evaluate("document.querySelector('.edit-player video').currentTime") - 8) < .1, (kept, pg.evaluate("document.querySelector('.edit-player video').currentTime")))
    # close the app and open it again
    side("Timeline"); time.sleep(1.2); pg.goto("http://localhost:4173/"); time.sleep(2.5)
    ok("opens where it was", (n("picture"), n("captions"), n("names")) == want and "Prophet Mensah" in pg.locator(".tml-names").inner_text(), (n("picture"), n("captions"), n("names")))
    side("Colour"); ok("same moment, colour still on", abs(pg.evaluate("document.querySelector('.ac-frame video.front').currentTime") - pos) < .1 and pg.get_by_role("button", name="Turn auto colour off").count() == 1)
    side("Edit"); time.sleep(.5); ok("edit back too", pg.locator(".etl-times").inner_text().split("Clip")[1] == kept.split("Clip")[1]); side("Auto captions"); time.sleep(1); ok("captions back too", n("captions") > 5)
    side("Timeline"); pg.get_by_role("button", name="Open another…").click(); time.sleep(.5); ok("closing offers it again", pg.get_by_role("button", name=re.compile("Continue")).count() == 1); pg.get_by_role("button", name=re.compile("Continue")).click(); time.sleep(1.5); ok("and it comes back", (n("picture"), n("captions"), n("names")) == want)
    # an hour of captions: how long the page is busy while 6 s of video play
    big = [{**w, "start": w["start"] + k * 26, "end": w["end"] + k * 26} for k in range(130) for w in W0]
    pg.evaluate("w=>{const k=Object.keys(localStorage).find(k=>k.startsWith('joshgrade-captions:'));localStorage[k]=JSON.stringify({at:1,t:{language:'en',duration:3400,words:w}})}", big)
    side("Auto captions"); time.sleep(1); pg.goto("http://localhost:4173/"); time.sleep(3); 
    if not pg.locator(".cue").count(): side("Video") if pg.get_by_role("tab", name="Video", exact=True).get_attribute("aria-selected") != "true" else 0; side("Auto captions"); time.sleep(3)
    if not pg.locator(".cue").count(): add(); time.sleep(4)
    k = pg.locator(".cue").count(); pg.evaluate("""()=>{window.busy=0;window.worst=0;const c=new MessageChannel();let l=performance.now();c.port1.onmessage=()=>{const n=performance.now();if(n-l>12){busy+=n-l;worst=Math.max(worst,n-l)}l=n;c.port2.postMessage(0)};c.port2.postMessage(0);const v=document.querySelector('.player video');v.currentTime=1;v.play()}"""); time.sleep(6)
    g = pg.evaluate("[busy,worst]"); ok("an hour of captions doesn't hold up the video", k > 400 and g[1] < 400, f"{k} captions, page busy {g[0]:.0f} of 6000 ms, longest stop {g[1]:.0f} ms")
    ok("no page errors", not [e for e in errs if "abort" not in e.lower()], errs[:3]); b.close()
sys.exit(0 if all(checks) else 1)
