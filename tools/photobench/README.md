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

## After the colour-engine work (same 10 photos, same reference)

| JoshGrade | dE all | skin | neutrals | highlights | shadows | saturated | brightness | skin hue | skin chroma | highlight texture |
|---|---|---|---|---|---|---|---|---|---|---|
| as shot (PV2 + camera character) | 2.7 | 2.4 | 2.4 | 3.5 | 1.8 | 2.9 | -0.3 L* | +1.5° | ×0.96 | ×0.80 |
| Auto | 4.4 | 4.2 | 4.2 | 3.8 | 3.7 | 3.8 | +2.7 L* | +0.6° | ×1.07 | ×0.66 (was ×0.47) |

Auto is meant to differ from the camera (it lifts dark faces and balances light), so its dE is
not a target in itself; skin hue/chroma and highlight texture are. Still to do: Lightroom and
DPP reference exports (none yet), Sony ARW samples (none yet).

## Profiles, face-aware Auto, second photo set (vs the camera's own JPEG)

Set A = 10 wedding CR3s (AT8A81xx, daylight, white dress, dark skin). Set B = 12 CR3s from
two flash sessions (275A…, 0F0A…: studio and home, dark skin, saturated green/orange).

| JoshGrade | set | dE all | skin | neutrals | highlights | saturated | L* | skin hue | skin chroma | hl texture |
|---|---|---|---|---|---|---|---|---|---|---|
| Camera Match, as shot | A | 2.7 | 2.4 | 2.4 | 3.5 | 2.9 | -0.3 | +1.5° | ×0.96 | ×0.80 |
| Camera Match, as shot | B | 1.5 | 2.6 | 1.3 | 1.6 | 2.9 | -0.3 | +0.5° | ×1.03 | ×0.99 |
| Camera Match + Auto (face-aware) | A | 4.2 | 4.7 | 3.8 | 4.0 | 4.0 | 0.0 | +0.6° | ×1.17 | ×0.73 |
| Camera Match + Auto (face-aware) | B | 3.2 | 4.5 | 2.9 | 2.8 | 4.2 | -1.7 | -0.2° | ×1.10 | ×0.97 |
| JoshGrade Standard (preview), as shot | A | 3.5 | 4.3 | 3.0 | 2.1 | 6.6 | -0.7 | +4.3° | ×0.87 | ×0.67 |
| JoshGrade Standard (preview), as shot | B | 6.4 | 11.3 | 5.3 | 3.2 | 10.4 | +9.2 | +5.6° | ×0.97 | ×0.57 |

Standard is not yet good enough to be the default (too bright on flash work, weaker colour); it
will be calibrated against Lightroom Adobe Color exports.

Per-photo Camera Match fits vary a lot in their colour matrix (standard deviation 0.2-0.4 per
entry across set A) even though the results match the camera closely: Camera Match follows each
JPEG, it is not a stable camera profile. That is why Standard exists as a separate profile.

Old edits: version 1 renders are pixel-identical to the engine before the colour work
(examples/pvcheck.rs, 12 renders incl. Auto and a heavy edit, max difference 0).
Hard-light checks: examples/scenarios.rs (tungsten, backlit, mixed, under-exposed).
