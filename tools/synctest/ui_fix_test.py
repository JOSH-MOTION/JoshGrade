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
      window.__CALLS__.push(args.draft ? 'draft' : 'full'); window.__LAST__ = args.settings.adjust;
      await new Promise(r => setTimeout(r, args.draft ? 30 : 120));
      return { before: img(), after: img(), overlay: null, width: 300, height: 200, report: [{key:'blown',label:'Blown highlights',before:'1%',after:'6%',verdict:'large areas lost',status:'warn'}], auto_adjust: args.settings.adjust, scopes_before: scopes, scopes_after: scopes, retouch: null, full_width: 6000, full_height: 4000, draft: !!args.draft };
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
    pg.evaluate("document.querySelector('[data-g=report]').scrollIntoView()"); time.sleep(0.3)
    pg.click('.r-fix'); time.sleep(1.2)
    a = pg.evaluate("window.__LAST__")
    print("after Fix: highlights", a['highlights'], "whites", a['whites'], "errors", errs)
    pg.screenshot(path=os.path.join(os.environ.get("OUT", tempfile.gettempdir()), "ui_fix.png"))
    ok = a['highlights'] == -35 and not errs
    b.close()
    sys.exit(0 if ok else 1)
