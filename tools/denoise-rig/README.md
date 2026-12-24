# Denoise rig

Compares the raw viewer's noise reduction settings on real frames, outside the app. It runs the
app's own WebGL `Pipeline` (`ui/src/lib/viewer/pipeline.ts`) and draws the same crop under each
setting side by side. Each crop shows the GPU time of its develop and the noise it measured. It
was used on 2026-11-11 to choose `DENOISE` (brightness 2, colour 3) and the median-referenced
bilateral on the user's ISO 640–10000 A6700 frames.

Everything it reads and writes stays in the repo, in the git-ignored `data\dev\denoise-rig\`.

## 1. Dump frames

```powershell
. .\scripts\env.ps1
cargo run -p pickadee-raw --example dump_cfa -- <raw file>
```

This writes `<name>.bin`, `.json`, `.small.jpg` and `.full.jpg` into `data\dev\denoise-rig\`, and
only reads the raw. Three frames from 2026-11-07 are already there: DSC09521 at ISO 8000, DSC09544
at ISO 10000 and DSC09546 at ISO 640.

## 2. Open the rig

Run
`node node_modules/vite/bin/vite.js --config tools/denoise-rig/vite.config.mjs --bypass-lock`. Then open:

```
http://127.0.0.1:1431/?f=2026-11-07_073107_DSC09521&x=0.675&y=0.483&s=1&w=640&h=440&v=off,chroma,default&save
```

| Parameter | Meaning |
|---|---|
| `f` | the dumped frame's name |
| `x`, `y` | the crop's centre, as fractions of the frame (the AF point or the eye) |
| `s` | device pixels per sensor pixel: 1 is 100%, 4 shows single pixels |
| `w`, `h` | the crop in device pixels |
| `v` | the settings to compare, from `VARIANTS` in `main.ts`; `default` is what the app ships |
| `save` | also writes each crop as a PNG into `data\dev\denoise-rig\out\` |

The timings wait for the GPU, which the app's own `developMs` doesn't do without noise reduction.
In the built-in browser pane they come from the Intel UHD 630. The app runs on the GTX 1050 Ti,
about four times faster. A hidden pane runs the page in the background, so it is slow.

## Scripts

- `calibrate_noise.py`: where each low quantile of the probe's block Laplacians lands for white
  noise; `sigma` in `pipeline.ts` uses the 2% one (2.341).
- `raw_outliers.py <name> [x0 y0 x1 y1]`: same-colour photosite outliers in a patch of a dumped
  frame. This is how the dark specks on white feathers at ISO 8000 were traced to noise (red near
  black in bluish light, pulled into all three channels by the demosaic), not to the sensor.

The developer-app checks of the same work, with their scripts, logs and screenshots, are in
`data\dev\denoise-check\checks\`.
