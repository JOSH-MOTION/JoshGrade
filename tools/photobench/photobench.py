#!/usr/bin/env python3
"""JoshGrade photo bench: measure JoshGrade's renderings against reference renderings
(Lightroom, Canon DPP, the camera's own JPEG) and write a report.

Layout of a bench folder:
  raw/            the RAW files (CR3, ARW, ...)
  refs/<name>/    reference exports, same file stem as the RAW (e.g. refs/lightroom/AT8A8132.jpg)
                  "camera" is filled automatically from the JPEG embedded in each RAW.
  out/            written by this tool (renders, report.html, scores.json)

Usage: photobench.py BENCH_DIR [--long 1600] [--bin path/to/benchrender]

What is measured (all at the same size, lens corrections off, orientation matched):
  - CIEDE2000 colour difference (dE00) per pixel, summarised for: whole image, skin (faces),
    neutrals (reference chroma < 8), highlights (L > 85), shadows (L < 20), saturated (C > 40)
  - skin hue angle difference (degrees) and skin chroma ratio, in OKLCh
  - overall brightness difference (median L*), and how much of the image is pure white/black
Lower dE is closer to the reference. dE00 < 2 is hard to see; 2-5 noticeable side by side; > 10
clearly different.
"""
import argparse, glob, html, json, os, subprocess, sys
import numpy as np
from PIL import Image, ImageOps
from skimage.color import rgb2lab, deltaE_ciede2000

RAW_EXT = (".cr3", ".cr2", ".arw", ".nef", ".dng", ".raf", ".orf", ".rw2")


def load(path, size=None):
    im = ImageOps.exif_transpose(Image.open(path)).convert("RGB")
    if size:
        im = im.resize(size, Image.LANCZOS)
    return np.asarray(im, np.float32) / 255.0


def oklch(rgb):
    lin = np.where(rgb <= 0.04045, rgb / 12.92, ((rgb + 0.055) / 1.055) ** 2.4)
    M1 = np.array([[0.4122214708, 0.5363325363, 0.0514459929], [0.2119034982, 0.6806995451, 0.1073969566], [0.0883024619, 0.2817188376, 0.6299787005]])
    M2 = np.array([[0.2104542553, 0.7936177850, -0.0040720468], [1.9779984951, -2.4285922050, 0.4505937099], [0.0259040371, 0.7827717662, -0.8086757660]])
    lms = np.cbrt(lin @ M1.T)
    lab = lms @ M2.T
    C = np.hypot(lab[..., 1], lab[..., 2])
    H = np.degrees(np.arctan2(lab[..., 2], lab[..., 1])) % 360
    return lab[..., 0], C, H


def stats(cand, ref, skin):
    lab_c, lab_r = rgb2lab(cand), rgb2lab(ref)
    de = deltaE_ciede2000(lab_r, lab_c)
    Lr = lab_r[..., 0]
    Cr = np.hypot(lab_r[..., 1], lab_r[..., 2])
    regions = {
        "all": np.ones(de.shape, bool),
        "skin": skin,
        "neutrals": (Cr < 8) & (Lr > 15) & (Lr < 95),
        "highlights": Lr > 85,
        "shadows": Lr < 20,
        "saturated": Cr > 40,
    }
    out = {}
    for k, m in regions.items():
        out[f"dE_{k}"] = float(np.mean(de[m])) if m.sum() > 200 else None
    out["dE_p95"] = float(np.percentile(de, 95))
    # highlight detail: texture (local contrast) left in the bright areas, ours vs reference
    # (> 1 = more detail kept than the reference)
    hm = Lr > 85
    if hm.sum() > 500:
        def tex(L):
            gx = np.abs(np.diff(L, axis=1))[:-1, :]
            gy = np.abs(np.diff(L, axis=0))[:, :-1]
            return (gx + gy)[hm[:-1, :-1]].mean()
        out["hl_detail"] = float(tex(lab_c[..., 0]) / max(tex(Lr), 1e-6))
        # colour blotches in near-white areas (pink/cyan clipping artefacts): 95th percentile of
        # chroma there, ours minus the reference's
        _, Cc, _ = oklch(cand[hm])
        _, Cf, _ = oklch(ref[hm])
        out["hl_blotch"] = float((np.percentile(Cc, 95) - np.percentile(Cf, 95)) * 100)
    else:
        out["hl_detail"] = out["hl_blotch"] = None
    out["L_diff"] = float(np.median(lab_c[..., 0]) - np.median(Lr))
    out["white_pct"] = float((cand.min(-1) > 0.99).mean() * 100)
    out["ref_white_pct"] = float((ref.min(-1) > 0.99).mean() * 100)
    if skin.sum() > 200:
        _, Cc, Hc = oklch(cand[skin])
        _, Cf, Hf = oklch(ref[skin])
        dh = ((Hc - Hf + 180) % 360) - 180
        out["skin_hue_shift"] = float(np.median(dh))  # + = towards yellow/orange... see note in report
        out["skin_chroma_ratio"] = float(np.median(Cc) / max(np.median(Cf), 1e-6))
    else:
        out["skin_hue_shift"] = out["skin_chroma_ratio"] = None
    return out, de


def heat(de):
    v = np.clip(de / 15.0, 0, 1)
    rgb = np.stack([v, np.clip(1.6 - 2 * abs(v - 0.5) * 2, 0, 1) * (v > 0.2), 1 - v], -1) * 255
    return Image.fromarray(rgb.astype(np.uint8))


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("bench")
    ap.add_argument("--long", type=int, default=1600)
    ap.add_argument("--bin", default=os.path.expanduser("/home/claude/target/release/examples/benchrender"))
    ap.add_argument("--out", default="out", help="results folder inside the bench (one per engine version)")
    ap.add_argument("--skip-render", action="store_true", help="reuse JoshGrade renders already in --out")
    ap.add_argument("--engines", default="", help="comma list of refs/ folders (e.g. rawtherapee,darktable) to score as candidates against the remaining references, next to JoshGrade")
    a = ap.parse_args()
    B = os.path.abspath(a.bench)
    out = os.path.join(B, a.out)
    os.makedirs(out, exist_ok=True)
    raws = sorted(f for f in glob.glob(os.path.join(B, "raw", "*")) if f.lower().endswith(RAW_EXT) and os.path.getsize(f) > 0)
    if not raws:
        sys.exit("no RAW files in raw/")
    # camera reference: the JPEG inside each RAW
    cam = os.path.join(B, "refs", "camera")
    os.makedirs(cam, exist_ok=True)
    for r in raws:
        stem = os.path.splitext(os.path.basename(r))[0]
        dst = os.path.join(cam, stem + ".jpg")
        if not os.path.exists(dst):
            for tag in ("-JpgFromRaw", "-PreviewImage"):
                data = subprocess.run(["exiftool", "-b", tag, r], capture_output=True).stdout
                if len(data) > 100000:
                    open(dst, "wb").write(data)
                    # carry the RAW's orientation so the reference is upright too
                    subprocess.run(["exiftool", "-q", "-overwrite_original", "-tagsFromFile", r, "-Orientation", dst], capture_output=True)
                    break
    if not a.skip_render:
        subprocess.run([a.bin, out, str(a.long)] + raws, check=True)
    engines = [e for e in a.engines.split(",") if e]
    refs = sorted(d for d in os.listdir(os.path.join(B, "refs")) if os.path.isdir(os.path.join(B, "refs", d)) and d not in engines)
    cands = ["jg_std_asshot", "jg_std_auto", "jg_cam_asshot", "jg_cam_auto"]
    # other RAW developers scored the same way: their export, upright and at JoshGrade's size
    for e in engines:
        for r in raws:
            stem = os.path.splitext(os.path.basename(r))[0]
            src = [p for p in glob.glob(os.path.join(B, "refs", e, stem + ".*")) if p.lower().endswith((".jpg", ".jpeg", ".png", ".tif", ".tiff"))]
            dst = os.path.join(out, f"{stem}__{e}.png")
            if src and not os.path.exists(dst):
                size = Image.open(os.path.join(out, f"{stem}__skin.png")).size
                ImageOps.exif_transpose(Image.open(src[0])).convert("RGB").resize(size, Image.LANCZOS).save(dst)
        cands.append(e)
    rows, scores = [], []
    for r in raws:
        stem = os.path.splitext(os.path.basename(r))[0]
        skin_img = Image.open(os.path.join(out, f"{stem}__skin.png"))
        size = skin_img.size
        skin = np.asarray(skin_img) > 127
        info = json.load(open(os.path.join(out, f"{stem}__info.json")))
        for ref in refs:
            rp = [p for p in glob.glob(os.path.join(B, "refs", ref, stem + ".*")) if p.lower().endswith((".jpg", ".jpeg", ".png", ".tif", ".tiff"))]
            if not rp:
                continue
            R = load(rp[0], size)
            for c in cands:
                C = load(os.path.join(out, f"{stem}__{c}.png"), size)
                st, de = stats(C, R, skin)
                hp = os.path.join(out, f"{stem}__{c}__vs__{ref}__dE.png")
                heat(de).save(hp)
                st.update(photo=stem, ref=ref, cand=c, camera=info.get("camera"), iso=info.get("iso"))
                scores.append(st)
                rows.append((stem, ref, c, os.path.relpath(rp[0], out), f"{stem}__{c}.png", os.path.basename(hp), st))
    json.dump(scores, open(os.path.join(out, "scores.json"), "w"), indent=1)

    # summary per (candidate, reference)
    def mean(k, rs):
        v = [x[k] for x in rs if x.get(k) is not None]
        return (sum(v) / len(v)) if v else None
    summary = []
    for ref in refs:
        for c in cands:
            rs = [s for s in scores if s["ref"] == ref and s["cand"] == c]
            if rs:
                summary.append(dict(ref=ref, cand=c, n=len(rs), **{k: mean(k, rs) for k in ["dE_all", "dE_skin", "dE_neutrals", "dE_highlights", "dE_shadows", "dE_saturated", "dE_p95", "L_diff", "skin_hue_shift", "skin_chroma_ratio", "white_pct", "ref_white_pct", "hl_detail", "hl_blotch"]}))
    json.dump(summary, open(os.path.join(out, "summary.json"), "w"), indent=1)
    f = lambda v, d=1: "–" if v is None else f"{v:.{d}f}"
    h = ["<!doctype html><meta charset=utf-8><title>JoshGrade photo bench</title><style>body{font:13px system-ui;background:#151515;color:#ddd;margin:20px}table{border-collapse:collapse}td,th{border:1px solid #333;padding:4px 8px;text-align:right}th{background:#222}img{height:220px;margin-right:4px}.row{margin:18px 0;border-top:1px solid #333;padding-top:10px}</style>",
         "<h1>JoshGrade photo bench</h1><p>Lower dE00 = closer to the reference. Skin hue shift in degrees (OKLCh; + means more yellow/orange than the reference). Skin chroma ratio &gt; 1 = more saturated skin.</p>",
         "<h2>Summary</h2><table><tr><th>reference</th><th>JoshGrade</th><th>photos</th><th>dE all</th><th>dE skin</th><th>dE neutrals</th><th>dE highlights</th><th>dE shadows</th><th>dE saturated</th><th>dE p95</th><th>brightness diff (L*)</th><th>skin hue shift °</th><th>skin chroma ×</th><th>pure white % (ours / ref)</th><th>highlight detail ×</th></tr>"]
    for s in summary:
        h.append(f"<tr><td>{s['ref']}</td><td>{s['cand']}</td><td>{s['n']}</td><td>{f(s['dE_all'])}</td><td>{f(s['dE_skin'])}</td><td>{f(s['dE_neutrals'])}</td><td>{f(s['dE_highlights'])}</td><td>{f(s['dE_shadows'])}</td><td>{f(s['dE_saturated'])}</td><td>{f(s['dE_p95'])}</td><td>{f(s['L_diff'])}</td><td>{f(s['skin_hue_shift'])}</td><td>{f(s['skin_chroma_ratio'],2)}</td><td>{f(s['white_pct'],2)} / {f(s['ref_white_pct'],2)}</td><td>{f(s['hl_detail'],2)}</td></tr>")
    h.append("</table><h2>Photos</h2>")
    for stem, ref, c, rp, cp, hp, st in rows:
        h.append(f"<div class=row><b>{html.escape(stem)}</b> — {html.escape(ref)} vs {c} — dE all {f(st['dE_all'])}, skin {f(st['dE_skin'])}, highlights {f(st['dE_highlights'])}, skin hue {f(st['skin_hue_shift'])}°<br><img src='{html.escape(rp)}' title=reference><img src='{cp}' title=JoshGrade><img src='{hp}' title='difference (blue = same, red = very different)'></div>")
    open(os.path.join(out, "report.html"), "w").write("\n".join(h))
    for s in summary:
        print(f"{s['ref']:10} {s['cand']:10} n={s['n']:2} dE all {f(s['dE_all'])} skin {f(s['dE_skin'])} neutrals {f(s['dE_neutrals'])} highlights {f(s['dE_highlights'])} shadows {f(s['dE_shadows'])} saturated {f(s['dE_saturated'])} | L {f(s['L_diff'])} skin hue {f(s['skin_hue_shift'])}° chroma x{f(s['skin_chroma_ratio'],2)} | highlight detail x{f(s['hl_detail'],2)} blotch {f(s['hl_blotch'],2)} | pure white {f(s['white_pct'],2)}% (ref {f(s['ref_white_pct'],2)}%)")


if __name__ == "__main__":
    main()
