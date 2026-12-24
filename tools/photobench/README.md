# Photo bench

Measures JoshGrade's photo rendering against reference renderings (Lightroom, Canon DPP, the
camera's own JPEG) with CIEDE2000 colour differences by region (skin, neutrals, highlights,
shadows, saturated colours), skin hue/chroma in OKLCh, and brightness.

    cargo build --release -p grade-cli --example benchrender
    python3 tools/photobench/photobench.py BENCH_DIR --long 1600

BENCH_DIR/raw/ holds the RAW files; BENCH_DIR/refs/<name>/ the reference exports with the same
file names (camera JPEGs are extracted automatically). Results: BENCH_DIR/out/report.html.

## How to export references

Lightroom Classic: import the RAWs, select all, Develop > Reset (Adobe Color, current process
version, no edits). Turn OFF lens corrections (Lens Corrections > Profile unticked) and keep
the crop at none. Export: JPEG, quality 100, sRGB, full size, file name = original name.
Put them in refs/lightroom/. Do the same with Lightroom "Auto" (press Auto on all, export to
refs/lightroom_auto/), and with Canon DPP defaults (refs/dpp/).

## Baseline (2026-12-24, 10 Canon EOS R CR3s, vs the camera's own JPEG)

| JoshGrade | dE all | skin | neutrals | highlights | shadows | saturated | brightness | skin hue | skin chroma |
|---|---|---|---|---|---|---|---|---|---|
| as shot | 2.8 | 3.0 | 2.5 | 3.6 | 1.9 | 3.0 | -0.3 L* | +5.8° | ×0.90 |
| Auto | 5.3 | 4.3 | 5.7 | 4.1 | 4.1 | 5.1 | +6.9 L* | +4.6° | ×1.09 |
