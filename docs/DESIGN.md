# Design notes: a standalone job sender for the GCC Mercury LaserPro I

Status: exploration. Nothing is built yet. The decisions marked **open** are the owner's to make.

## Why a separate program

Open-GCCLaser (the sibling project) is a Windows printer driver that reproduces GCC's GL358 output
byte for byte. It works, and it stays as it is. Its limits come from being a printer driver:

- **Windows policy.** It is a v3 (GDI) printer driver. Microsoft is phasing out third-party v3 drivers
  (2025–2027), and Windows Protected Print Mode (opt-in, Windows 11 24H2+) blocks them outright.
- **Signing.** Windows installs only signed drivers, so users must trust a self-signed certificate.
- **What the program sends.** A driver only sees what Windows GDI hands it. Thin outlines may arrive
  as filled shapes, colours arrive already converted, and there is no preview before the job goes out.
- **Windows only, CorelDRAW-centred.**

A sender app opens a design file itself, shows what will happen, and writes the job straight to the
laser's serial or parallel port. No driver, no certificate, and it can run on Linux or macOS too.

## What carries over from Open-GCCLaser

All of it is the owner's own work, so it can be reused freely here (see Licensing).

| Asset | Where | Use here |
|---|---|---|
| Mercury job encoder, C, no Windows dependencies | `src/gcc/merc.c`, `merc.h` (~470 lines) | The job writer, as-is |
| Reference encoder, Python | `tools/merctest/mercref.py`, `tools/gccview/gccview.py` | The same, in Python; already byte-exact on every capture |
| Golden captures from GL358 | `tests/golden/*.prn` (17), `tests/rotary/` | Regression tests: the encoder must keep rebuilding them byte for byte |
| GL358's rendering rules, with addresses | `docs/REBUILD_SCOPE.md` §2 | Dither screens, error diffusion, 3D levels, stamp shoulder, cluster, vector sorting |
| Dither tables | `src/plotter/gl358_screens.h` | Halftoning |
| `.MER` settings files | `src/lib/mercfile.c` | Load GL358 pen libraries |
| Serial and LPT know-how | README "Connecting the laser", `tools/lptdiag` | Transport: 57600 8N1 RTS/CTS works; PL2305 USB-parallel doesn't |

The point: everything after "rows of dots and paths in page dots" is solved and tested. The new work is
everything before it (reading designs) and around it (UI, preview, sending).

## Pipeline

```
design file ──► scene (paths with fill/stroke colour, stroke width, images)
             ──► split: strokes that are cuts  → vector paths per pen
                         everything else       → raster per pen (grey, 3D level, or solid)
             ──► halftone / 3D / stamp (GL358's rules, then optional improvements)
             ──► encoder (merc) ──► .prn file and/or serial/LPT port
             ──► preview of the same rows and paths before sending
```

Cut rule: the program decides, not GDI. Default as GL358: a stroke is a cut when it is "thin"; the
threshold is a setting (hairline only, or anything ≤ N mm), which also settles the "thin outlines"
question from Open-GCCLaser's test plan.

## Inputs, in order

1. **SVG** first: Inkscape's native format, and CorelDRAW exports it. Vectors, colours and stroke widths
   come through exactly, so cuts and pens can be decided reliably.
2. **Images** (PNG/JPG/BMP) for photo engraving.
3. **PDF** later: rendering it is easy, but pulling cut paths out of a PDF is harder.
4. CorelDRAW users keep printing through Open-GCCLaser, or export SVG.

## Improvements over GL358 (all opt-in; GL358-identical output stays the default)

- Preview with head path and a job time estimate.
- Cutting: passes per pen, inside-first order by default, overcut, shorter travel between paths.
- Raster: per-material tone curve, more photo dithering choices, scan-offset correction between
  left-to-right and right-to-left rows.
- Material presets, stored as `.MER` files so GL358 and Open-GCCLaser can read them.
- Send queue with pause/cancel (the laser buffers 16 MB; serial runs ~5.6 KB/s).

## Safety rules (carried over)

- A pen sent at 0 % fires at what looks like full power: Power 0 means the pen is off and nothing is sent.
- Clamp power 0–100 %, speed to the machine limit, PPI to its range, before encoding.
- Every encoder change re-runs the golden captures. Any output change that isn't opt-in is a bug.
- New modes: check as a file first, then low power on scrap.

## Open decisions

1. **Name** (working name: OpenGCCLaser-Sender).
2. **Language / UI stack:**
   - *Python + Qt (PySide6)*: fastest to explore; reuses `mercref.py` directly; runs on Windows, Linux,
     macOS; SVG via `svgelements`, raster via Pillow/numpy, PDF via `pypdfium2`, ports via `pyserial`.
     Ship as a PyInstaller build. Slower on large rasters unless numpy is used.
   - *C# / .NET (WinForms or Avalonia)*: native Windows feel, fast; calls `merc.c` as a small DLL.
     Cross-platform only with Avalonia.
   - *C++ / Qt*: reuses all C code directly; most work.
   Recommendation: Python + Qt for the exploration; the encoder and rules are small enough to port
   later if speed demands it.
3. **License** for this repo and for Open-GCCLaser. Open-GCCLaser has no license file, which legally
   means nobody else may reuse it. MSPLOT-derived code there is MIT. A permissive license (MIT) on both
   keeps it simple; GPL would require derived apps to stay open.
4. **Public or private** while exploring.

## First milestone (proposal)

Command-line only: `send design.svg --port COM7` (or `--out job.prn`).
- SVG: filled shapes → B/W raster with GL358's 8×8 dither; hairline/thin strokes → cuts on the nearest pen.
- Pens from a `.MER` file.
- Check: the encoder rebuilds the 17 golden captures; the same simple SVG gives the same job as
  Open-GCCLaser printing it from CorelDRAW (within the rounding a different rasteriser gives).
- Then a small GUI with preview.
