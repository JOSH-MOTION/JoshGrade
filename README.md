# JoshGrade

Offline automatic photo correction and colour grading for Mac.

Drop in photos (JPEG, PNG, TIFF, WebP, HEIC or camera RAW, including Canon CR3). JoshGrade measures each one, fixes what's wrong, applies a look, and saves the result. Nothing is uploaded; everything runs on your laptop.

## What it fixes on its own

Each photo is measured and corrected using standard editing rules:

| Problem | Rule | What it does |
|---|---|---|
| Colour cast (yellow, blue, green, magenta) | Neutral things should be neutral | Finds whites and greys in the photo and balances them. Cross-checks the whole scene, so a blue sky or a yellow wall isn't mistaken for a cast. |
| Too bright / too dark | Midtones should sit near mid-grey | Brings exposure down or up, but won't brighten a photo that's meant to be dark (stage, night, dark backgrounds) or darken a bright, airy one. |
| Hazy, washed out | Use the full range | Sets a true black and a clean white. |
| Crushed shadows | Keep detail in the darks | Opens up shadows gently. |
| Flat or harsh | Healthy separation | Adds contrast to flat photos, softens very harsh ones. |
| Bright highlights clipping | Highlights roll off, never clip | Smooth highlight recovery for skies, windows and white clothes. |
| Dull or garish colour | Vibrance, not saturation | Lifts muted colour, calms loud colour. |
| Skin | Skin is protected | Detects skin tones and keeps them out of colour shifts, so faces never go orange or grey. |

The app lists exactly what it changed for each photo, under **What JoshGrade fixed**.

## Looks

On top of the correction, pick a look: **Normal** (only the automatic correction, no styling), **Natural**, **Vivid**, **Warm**, **Cinematic**, **Moody**, **Bright & Airy**, **Film**, **Black & White**. Strength goes from 0% (original) to 200%. Double-click any slider to reset it.

## Checking a photo is correct

The **Check** panel measures the photo, so you can see whether it's right instead of guessing:

- **Histogram**: red, green, blue and brightness from shadows (left) to highlights (right). The corner triangles light up when shadows are crushed to black (blue) or highlights are blown to white (red).
- **Exposure verdict**: *Underexposed*, *Exposure looks right* or *Overexposed*, judged from the midtones.
- **Show clipping** (or press **J**): paints blown highlights red and crushed shadows blue on the photo.
- **Colour wheel**: every colour in the photo plotted around a circle. Angle is the colour, distance from the centre is how intense it is. Each of the 8 colour bands has a spoke. A colour that's so strong it's losing detail turns its spoke **red** and gets a **!**. JoshGrade tones those colours down automatically, and the wheel shows how much.
- Switch between **Graded** and **Original** to compare the measurements.
- Hover over **Shadows**, **Midtones**, **Highlights** (or anywhere on the histogram), any slider name or any report line for a plain-language explanation.

The **Report** at the bottom measures the original and the current grade the same way (exposure, blown highlights, crushed shadows, colour cast, contrast, colour intensity, colours losing detail, skin) and updates live as you change things.

## Auto retouch (portraits)

Turn on **Retouch › Auto retouch** and JoshGrade finds every face and retouches the skin the way a careful retoucher would:

- **Blemishes**: acne, spots and marks are healed with the colour of the skin around them plus real pore texture from nearby skin, so nothing looks painted over.
- **Smooth skin**: frequency separation. Pores and fine texture always stay; only blotchiness is reduced, and strong features (smile lines, the shape of the face) pass through. It adapts to each face, so smooth skin is barely touched.
- **Even out redness**: red patches go back to the person's *own* skin colour. It never lightens or greys skin.
- **Calm shine**: tones down oily highlights.
- **Protected**: eyes, lashes, brows, lips, hair, beards and stubble, nostrils. Moles, beauty marks and freckles are kept unless you untick them.

Everything is measured relative to the face size and in ratios of brightness, so it works the same on a headshot or a full-length shot, and on every skin tone. The face engine (53 MB) downloads once, then everything runs offline on your Mac.

## Fine-tuning

With **Auto grade** on, JoshGrade sets the sliders for you: the number shows what it chose (marked *auto*, with a small blue tick under the slider). Move a slider to adjust from there; double-click to go back to the auto value. Turn **Auto grade** off to see the photo without the automatic correction.

Everything can be adjusted:

- **Light**: Exposure, Contrast, Highlights, Shadows
- **Colour**: Temperature, Tint, Vibrance, Saturation
- **Colour mix**: Hue, Saturation and Luminance for Red, Orange, Yellow, Green, Aqua, Blue, Purple and Magenta. Click a colour on the wheel to jump to it.

### Masks (local adjustments)

Change one part of the photo only, like Lightroom's Masking panel:

- **Person**, **Sky**, **Background**: found automatically (the edges are snapped to hair and outlines).
- **Brush**: paint where you want the change (Paint / Erase, Size, Feather, Flow; `[` and `]` change the size).
- **Linear**: a soft graduated filter. **Radial**: a soft oval you can move, resize and turn.

Each mask has its own Exposure, Contrast, Highlights, Shadows, Temperature, Tint, Saturation and Clarity, plus Invert and Amount. `O` shows the mask in red. Person / Sky / Background need a one-time 41 MB download, then work offline. Presets and "use for all photos" carry the automatic masks over; painted and placed masks stay with their own photo.

Each photo keeps its own settings. **Use these settings for all photos** copies the current ones to every photo, and each photo still gets its own automatic correction.

## Saving

Nothing is saved until you click **Save this photo…** (you pick the name and folder) or **Save all photos…** (you pick a folder). Originals are never changed, and existing files are never overwritten.

## RAW files look like your camera

A RAW file developed with no styling looks flat and grey next to the camera's own picture. Every RAW carries the camera's JPEG inside it, so JoshGrade measures the camera's rendering from it (its tone curve and its colour style, e.g. Canon Picture Style) and applies the same to the RAW data. The starting point looks like the back of your camera, with the RAW's extra highlight and shadow detail.

## Using it with Photoshop

**Open in Photoshop** (under Save) sends the photo to Photoshop as a full-quality 16-bit TIFF, graded and retouched. It's saved in a "JoshGrade for Photoshop" folder next to the original.


Click **Export LUT for Photoshop** to save the current photo's grade as a `.cube` file. In Photoshop:

1. Layer › New Adjustment Layer › Color Lookup
2. 3DLUT File › Load 3D LUT… and pick the `.cube`

The grade is now a non-destructive layer you can mask or lower in opacity. The LUT works in Premiere, DaVinci Resolve, Final Cut and Lightroom (via Profiles) too. It assumes an sRGB document.

Tick **Also save a LUT for each photo** to get one `.cube` next to every graded file.

## Video: sync audio (like PluralEyes)

Switch to **Video › Sync audio**. Drop your camera clips and the separately recorded audio (Zoom, Tascam, lav recorder), or a whole card folder; JoshGrade sorts video from audio. Press **Sync**.

- Each clip is placed where its sound matches the recording, accurate to well under a millisecond (a frame is 33–40 ms).
- Works with very different microphones, echoey rooms, crowd noise and wind. Clips it can't place confidently are marked **check it** or **No match**, never silently placed in the wrong spot.
- **Clock drift**: on clips longer than about 90 seconds JoshGrade measures how much the camera's clock and the recorder's clock disagree, and corrects it on export.
- No recorder? Leave the recorder list empty and the cameras are lined up with each other (the longest clip is the reference).

Exports:
- **Save synced videos**: new files with the recorder's sound laid in. The picture is copied untouched (no re-encoding, no quality loss). Optionally keeps the camera's own sound as a second track. MOV gets 24-bit uncompressed audio; MP4 gets 320 kbps AAC.
- **Export timeline (XML)**: one sequence with every clip and every recorder file in place, cameras on separate tracks when they overlap. Several recorder files are laid out by the time each started recording (Zoom/Tascam/Sound Devices write it into the WAV), or one after another if the files carry no time. Premiere Pro: File › Import. DaVinci Resolve: File › Import › Timeline.

## Video: auto captions

Switch to **Video › Auto captions**, add a video and press **Generate captions**. Speech recognition runs on your Mac with Whisper (whisper.cpp); nothing is uploaded.

- **Caption engine**: Fast (148 MB), Accurate (488 MB, recommended) or Best (574 MB). Each is a one-time download; after that captions work offline.
- Language: detected automatically, or choose it. Option to translate into English. (Twi, Ga and Ewe aren't supported by the speech engine yet.)
- Every caption is timed from word timings, split at natural pauses and sentence ends, at most 2 lines of 42 characters (broadcast standard) by default.
- **16 caption templates**, each with a live animated preview over your video:
  - *Clean*: Classic, Box, Minimal (soft, spoken word highlighted), Typewriter (words type on)
  - *Social*: Hormozi (heavy capitals, spoken word pops in yellow), Beast (comic capitals bouncing in, colour per word), Word Pop (one big word at a time), Yellow Bold, Bubble (white sticker box)
  - *Music*: Karaoke (each word fills with gold as it's sung), Neon (pulsing glow), Cinematic (wide-spaced capitals, slow fade), Love Song (flowing script)
  - *Stylish*: Marker (tilted hand lettering), Glitch (red/blue split snapping in), Editorial (italic serif sliding up)
- Effects follow the word timings, so highlights land exactly on each word. Line length adapts to the video's shape (vertical or landscape), and size, position, lines and words-at-a-time can be changed.
- Fonts are bundled (open licences: Montserrat, Anton, Bangers, Bebas Neue, Great Vibes, Permanent Marker, Space Mono, DM Serif Display, Poppins), so templates look the same on every Mac.
- Edit any caption's text in the list; click a time to play from there.
- **Captions for Premiere**: the captions with their design and movement on a see-through video (ProRes 4444), to put on the track above your clip in Premiere, Resolve or Final Cut. The text is saved beside it as SRT. If a program shows them on black, tick *PNG video* and save again.
- **Save**: SRT (CapCut, YouTube, Facebook, or to restyle in Premiere), WebVTT, plain transcript; **Burn captions into the video** (H.264 MP4 for Instagram/TikTok/WhatsApp) or **Add as a caption track** (switchable, instant).

## Projects

Each piece of work can be a project: one `.joshgrade` file with the timeline, captions, trailer, edits, synced clips and the photo list with its edits. The videos and photos stay where they are; the project only points to them, so don't move or delete them.

- **File** (top left), or the keys: **Cmd/Ctrl+N** new, **O** open, **S** save, **Shift+S** save as. New projects go to *Documents › JoshGrade Projects* unless you choose another folder.
- **File** also lists previous projects, newest first. Double-clicking a project in the Finder or Explorer, or dropping it on the window, opens it too.
- An orange dot beside the name means there are changes that aren't saved in the project. Before another project opens, JoshGrade asks: *Save*, *Don't save* or *Cancel*. After *Don't save* a copy is still kept under *File › Left without saving* (the last 10 are kept).
- Closing the app needs no saving: it opens again exactly where you were.

### When photos or videos were moved

A project says where its files are; it doesn't hold copies. If some aren't there any more, a line at the bottom says so. JoshGrade looks beside the project and on the drives that are plugged in by itself; otherwise press **Find them…** and choose the folder or drive they are on now (folders inside are searched too), or one file by hand. Camera names repeat (C0001.MP4), so the folders above a file or its size must agree; when they don't, it asks. Every edit, cut and caption stays. *File › Find missing files…* checks at any time.

## Video: Timeline

**Video › Timeline** is the full editor: open one video, or a synced timeline (XML) with several cameras.

- **Project** (bottom left) holds your clips, pictures and music. Add files with the button or drop them in. Double-click one to open it in **Source**, mark the part you want (I and O), then insert it (`,`) or lay it over the video (`.`). Or drag it straight onto the timeline.
- **Program** (top middle) shows the edit. **Effect controls** (beside Source) has size, position, turn, volume and the settings of each effect on the chosen clip.
- **Effects** (beside Project): transitions, colour, movement, blur and texture, frame and fades, sound. Drag one onto a clip, or choose a clip and double-click the effect. *Copy* and *Use on all* carry them to other clips.
- **Timeline**: names, captions, a picture layer, the video or cameras, sound and music. Drag a clip to move it, pull its edges, split with the cutting tool. The eye and speaker switch a track off.
- **Auto cut** (under Cut) takes out covered lenses, lost focus, bumps, empty shots and long silences, and switches between synced cameras. Everything it takes out can be put back.
- **Volume**: click the sound of a clip on A1 and pull its line up or down (hold Shift for small steps), use the slider above the timeline, or press **[** and **]** for one decibel. *Same on all clips* copies it to every clip. The whole of A1 and A2 have their own volume under *Sound*. You hear it at once; when something is above 100% the rest is played lower, so the balance is right.
- **Export… (Cmd/Ctrl+E)**: see *Export* below. Or **Make a Premiere folder**: a timeline to import, with the clips, music, names and captions already in place. Effects, transitions and auto colour are not carried over to Premiere; export the video if you need those.

Keys: Space or J K L play, V choose, C cut, S split, M marker, I O mark in Source, `,` insert, `.` lay over, arrows one frame, Home and End, Delete, Cmd+Z undo, Cmd+S save, `` ` `` only the picture.

iPhone and camera HDR clips (HLG and HDR10) are brought to normal colours first, then graded, so the screen, the grade and the export agree and the video looks right everywhere. **Log footage** (flat and grey) is turned into a normal picture first, too: Canon C-Log, C-Log2 and C-Log3, Sony S-Log2 and S-Log3, Panasonic V-Log, Fujifilm F-Log and F-Log2, Nikon N-Log, DJI D-Log and Apple Log, with the curves and colour spaces the makers publish. Many Canon and Sony cameras write in the file that it is log, and then it happens by itself; otherwise choose it under *Colour › Filmed in* (Timeline) or *Grade* (Edit). DJI's D-Log M isn't published, so it isn't there: use DJI's own LUT for it.

Sharpen, grain, telephone, echo and music that goes down under speech are only in the export and in *Preview a minute*.

## Video: edit

**Video › Edit** does the everyday cuts without opening Premiere:

- **Trim and cut**: mark a start (I) and end (O), then *Keep only this part* or *Cut this part out*. The timeline shows what stays (green) and what's cut (striped). Press play to watch the edit, with the cut parts skipped.
- **Remove pauses**: finds the quiet gaps between words and takes them out, leaving a little breath so speech doesn't sound chopped. You can set the sensitivity and the shortest pause to cut.
- **Join**: add several clips and they become one video in list order (↑ ↓ to reorder). Different sizes are fitted to the first clip's frame.
- **Grade**: your photo looks work on video too. One grade is worked out from frames across all the clips, so every shot matches, and the paused frame shows it live.
- **Volume** for each clip, or the same on all of them.
- **Export… (Cmd/Ctrl+E)**: see below. Cuts get tiny audio fades, so they never click.

## Export

Timeline and Edit open the same window. Choose a preset (YouTube, Reels and TikTok, WhatsApp, ProRes, sound only) or set it yourself, and save your own presets.

- **What**: video and sound, video only, or **sound only** (MP3, M4A, WAV, FLAC). Everything, or only a part of it.
- **Picture**: H.264, H.265, ProRes 422 or 422 HQ; wide, tall (follows the face) or both; the size and frame rate of your video or others; High, Medium, Small or a bitrate you choose; fast with the video chip, or slower on the processor for the best picture. ProRes holds more colour than the 8 bits JoshGrade works in, so it avoids another loss but adds no colour.
- **Sound**: loudness for online (−14 LUFS), podcasts (−16), TV (−23), or left as it was recorded; bitrate or bits, channels and sample rate.
- **Captions** in the picture, and as a text file (SRT).

It shows about how big the file will be. A name that is taken gets a number; nothing is written over.

## Background jobs

Long videos are made in parts of at most 40 seconds. If something goes wrong (the video chip gives up, a drive falls asleep) only that part is made again, with the processor if the chip is gone. If an export fails for good, or the app is closed, the parts are kept for two days beside the result: **Try again**, or export with the same settings, goes on from there. The computer is kept awake while something is exported; closing a laptop's lid still puts it to sleep.

Exports run in the background: saving synced videos, burning captions and edit exports. **Jobs** (bottom left) shows the percentage and the time left of each, lets you stop it (nothing half-finished is left behind) and opens the result. The computer's video chip does the encoding when it has one that works (Apple, NVIDIA, AMD, Intel); otherwise the processor does. You can run several at once and keep grading photos while they run.

## Install

**Easiest:** open Terminal, paste this line and press Return:

```bash
curl -fsSL https://raw.githubusercontent.com/JOSH-MOTION/JoshGrade/main/install-mac.sh | bash
```

It downloads the finished app (about 126 MB) and puts it in Applications. Run the same line again any time to update; your edits stay. To build it from the source yourself instead, run `build-mac-from-source.sh`.

**Or by hand:**

1. Go to the [Releases page](https://github.com/JOSH-MOTION/JoshGrade/releases/latest) and download **JoshGrade_…_universal.dmg**. It runs on Apple Silicon and Intel Macs.
2. Open the .dmg and drag **JoshGrade** into **Applications**.
3. First launch only: macOS says it can't verify the developer, because the app isn't registered with Apple. Open **System Settings › Privacy & Security**, scroll down and click **Open Anyway**.

Share the same .dmg link with anyone who wants it. Nobody needs to install Rust or anything else.

## How new versions are built

Every push to `main` builds the Mac app on GitHub (see `.github/workflows/build-mac.yml`) and publishes a new release with the .dmg. You can also start a build by hand from the **Actions** tab › **Build Mac app** › **Run workflow**.

To change the version number, edit `version` in `src-tauri/tauri.conf.json`.

### Building on your own Mac (optional, for development)

Needs Rust (`curl --proto '=https' --tlsv1.2 -sSf https://sh.rustup.rs | sh`) and Node.js 18+. Then:

```bash
npm install
npm run app:dev   # run with live reload
npm run app       # build JoshGrade.app + .dmg into target/release/bundle
```

## Command line

There's also a command-line version for big batches:

```bash
npm run cli
./target/release/joshgrade-cli --look cinematic --strength 0.8 --out ~/Desktop/Graded ~/Pictures/Wedding
./target/release/joshgrade-cli --looks          # list looks
```

Options: `--look ID`, `--strength 0..1.5`, `--out DIR`, `--format jpeg|tiff|png`, `--lut`.

## Output

- **JPEG** (quality 95). When the original is a JPEG, the camera data (EXIF: date, camera, lens, orientation) and colour profile are copied across.
- **TIFF 16-bit** / **PNG 16-bit** for further editing without banding. Recommended for RAW files.
- Single photos are saved where you choose. "Save all" names files `name_graded.jpg` in the folder you pick. Originals are never touched.

## How it's built

```
crates/grade-core   the engine (Rust): decode, analyse, grade, export LUT
  decode.rs         JPEG/PNG/TIFF/WebP via `image`; RAW via `rawler` (incl. Canon CR3)
  analyze.rs        the editing rules – read this to see every decision
  grade.rs          turns the decisions into one per-pixel colour transform
  looks.rs          the looks (each is a handful of numbers; easy to add more)
  lut.rs            .cube export
crates/grade-cli    command-line tool
crates/media-core   video tools (Rust): audio sync, Whisper captions, ffmpeg exports
  sync.rs           loudness fingerprint + FFT cross-correlation, GCC-PHAT fine alignment, drift
  captions.rs       Whisper transcription, word timing, caption layout, SRT/VTT, burn-in
  templates.rs      caption templates → animated ASS subtitles (libass)
  export.rs         synced media files and Premiere/Resolve XML timelines
  multicam.rs       the Timeline: auto cut, layers, transitions, music, the Premiere folder
  fx.rs             effects and transitions
  tone.rs           one colour form for every camera, phone, photo and logo; HDR to SDR
  hold.rs           see-through captions with every still picture stored once
src-tauri           desktop app backend (Tauri 2)
src                 desktop app interface (React + TypeScript)
```

Tauri uses the Mac's built-in WebKit instead of bundling Chrome, so the app is a few MB rather than 100+ MB.

Because every correction is a single per-pixel transform, the on-screen preview, the saved photo and the exported LUT always match.

## Credits

- Face finder: [YuNet](https://github.com/opencv/opencv_zoo) (MIT), built in.
- Face map: BiSeNet face parsing ([face-parsing.PyTorch](https://github.com/zllrunning/face-parsing.PyTorch), MIT; ONNX from [uniface](https://huggingface.co/yakhyo/uniface-weights)), downloaded on first use. It was trained on CelebAMask-HQ, which is for non-commercial use. Check this before selling JoshGrade.
- Person mask: [MODNet](https://github.com/ZHKKKe/MODNet) (Apache-2.0; ONNX from [Xenova/modnet](https://huggingface.co/Xenova/modnet)), downloaded on first use.
- Sky mask: SegFormer-B0 ADE20K ([Xenova/segformer-b0-finetuned-ade-512-512](https://huggingface.co/Xenova/segformer-b0-finetuned-ade-512-512)), downloaded on first use. NVIDIA's SegFormer licence is for non-commercial use. Check this before selling JoshGrade.
- Models run with [tract](https://github.com/sonos/tract), pure Rust.

## Limits

- Blown-out areas (pure white in the original) can't be recovered; the app tells you when a photo has a lot of them.
- Corrections are global (whole-photo). It doesn't do local edits like brushing a face brighter.
- HEIC (iPhone) files open on Mac only (through macOS's built-in converter).
- RAW support comes from `rawler` (LGPL-2.1). A few very new camera models may not be supported yet.

## The learned grade

The auto grade learns from professional retouchers. For each of ~960 photos from MIT-Adobe FiveK (each one edited by a pro), JoshGrade worked out the exact settings that reproduce the pro's edit. It did the same for already-good photos (answer: leave them alone) and for deliberately spoiled ones (answer: undo the damage). A small model (boosted trees plus "what did pros do to the most similar photos") predicts those settings for a new photo from what a colourist looks at: brightness spread, colour casts in shadows, mids and highlights, colourfulness, clipping and skin. The editing rules' own answer is one of its inputs.

Distance from the pro edit on photos it never saw (mean ΔE, lower is better):

| Photos | Untouched | Old auto | Learned auto |
|---|---|---|---|
| Camera files edited by pros | 13.5 | 13.5 | **9.7** |
| Badly shot / processed | 10.8 | 9.8 | **7.6** |
| Already good (should stay) | 0 | 7.5 | **3.2** |

It's 3 MB, runs instantly and fully offline. Retrain it with `gradefit fit` + `train.py` (see `crates/grade-cli/src/bin/gradefit.rs`).
