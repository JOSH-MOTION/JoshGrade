"""Check the editor asks for quick (draft) renders while a slider moves and a full one after."""
import os, sys, tempfile, time
from playwright.sync_api import sync_playwright

MOCK = r"""
window.__CALLS__ = [];
const img = (() => { const c = document.createElement('canvas'); c.width = 300; c.height = 200; const g = c.getContext('2d'); g.fillStyle = '#7a8'; g.fillRect(0,0,300,200); return c.toDataURL('image/jpeg'); });
const scopes = { hist_r: Array(64).fill(1), hist_g: Array(64).fill(1), hist_b: Array(64).fill(1), hist_l: Array(64).fill(1), clip_high: 0, clip_low: 0, median: 0.5, exposure: 'good', wheel: Array(36).fill(0), bands: [] };
let cb = 0;
window.__TAURI_EVENT_PLUGIN_INTERNALS__ = { unregisterListener: () => {} };
window.__TAURI_INTERNALS__ = {
  transformCallback: (f) => { const id = ++cb; window['_' + id] = f; return id; },
  unregisterCallback: () => {},
  convertFileSrc: (p) => p,
  metadata: { currentWindow: { label: 'main' }, currentWebview: { label: 'main' } },
  invoke: async (cmd, args) => {
    if (cmd === 'preview') {
      window.__CALLS__.push(args.draft ? 'draft' : 'full');
      await new Promise(r => setTimeout(r, args.draft ? 30 : 120));
      return { before: img(), after: img(), overlay: null, width: 300, height: 200, report: [], auto_adjust: args.settings.adjust, scopes_before: scopes, scopes_after: scopes, retouch: null, full_width: 6000, full_height: 4000, draft: !!args.draft };
    }
    if (cmd === 'collect_photos') return { photos: ['/x/A.CR3'], skipped: [] };
    if (cmd === 'catalog_load') return JSON.stringify({ v: 1, photos: ['/x/A.CR3'], selected: '/x/A.CR3' });
    if (cmd === 'list_looks') return [{ id: 'natural', name: 'Natural', description: '' }];
    if (cmd === 'thumbnail') return img();
    if (cmd === 'look_thumbs') return [];
    if (cmd && cmd.startsWith('plugin:event')) return 1;
    window.__OTHER__ = (window.__OTHER__ || []).concat([cmd]);
    return [];
  },
};
"""

with sync_playwright() as p:
    b = p.chromium.launch()
    pg = b.new_page(viewport={"width": 1440, "height": 900})
    pg.add_init_script(MOCK)
    errs = []
    pg.on("pageerror", lambda e: errs.append(str(e)))
    pg.goto("http://localhost:4173/")
    time.sleep(2.5)
    pg.evaluate("window.__CALLS__ = []")
    # drag the first slider in the panel
    sl = pg.locator("input[type=range]").first
    box = sl.bounding_box()
    y = box["y"] + box["height"] / 2
    pg.mouse.move(box["x"] + box["width"] * 0.5, y)
    pg.mouse.down()
    for k in range(25):
        pg.mouse.move(box["x"] + box["width"] * (0.5 + k * 0.012), y)
        time.sleep(0.03)
    pg.mouse.up()
    time.sleep(1.0)
    calls = pg.evaluate("window.__CALLS__")
    print("calls:", " ".join(calls))
    print("drafts", calls.count("draft"), "full", calls.count("full"), "last", calls[-1] if calls else None)
    print("errors", errs)
    pg.screenshot(path=os.path.join(os.environ.get("OUT", tempfile.gettempdir()), "ui_draft.png"))
    b.close()
    ok = calls and calls[-1] == "full" and calls.count("draft") >= 3 and not errs
    sys.exit(0 if ok else 1)
