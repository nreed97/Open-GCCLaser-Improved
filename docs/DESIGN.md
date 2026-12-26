# Design notes: a standalone job sender for the GCC Mercury LaserPro I

Status: the job encoder, decoder and limit checks are built, and SVG outlines can be turned into cut jobs.
Nothing engraves or talks to the laser yet. The decisions marked **open** are the owner's to make.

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

The code and notes are the owner's own work, MIT licensed. The captures and dither tables come from GCC's
software and are listed in [NOTICE.md](../NOTICE.md).

| Asset | Where | Use here |
|---|---|---|
| Mercury job encoder, C | `src/gcc/merc.c`, `merc.h` | Ported to Rust: `src/encoder.rs`, `src/stamp.rs` |
| Reference encoder and decoder, Python | `tools/merctest/mercref.py`, `tools/gccview/gccview.py` | Ported to Rust: `src/capture.rs`, `src/decode.rs`, `src/preview.rs` |
| Captures from GL358 | `tests/golden/*.prn` (15), `tests/rotary/` (3), `tests/phase3/` (2) | Copied into `tests/`: the encoder must keep rebuilding them byte for byte |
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
             ──► encoder ──► .prn file and/or serial/LPT port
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
- Before encoding, refuse (never silently adjust) power outside 0–100 %, speed outside 0.1–100 %, PPI
  other than Auto or 30–1500, DPI outside 200–1000, and anything burned outside the 635 × 458 mm bed.
- Every encoder change re-runs the golden captures. Any output change that isn't opt-in is a bug.
- New modes: check as a file first, then low power on scrap.

## The encoder

`encode()` takes a job (pens, settings, raster rows, cut paths) and returns the bytes of a `.prn`. It
never touches a port.

### How its rules are known

| Rule | Known from |
|---|---|
| Header, pen table, PPI, scale, raster setup, frequencies for the captured speeds and PPI | Captures |
| Row packing, both row directions, run-up length, head moves, cuts, end of job | Captures |
| Home X offset (491 dots at 500 DPI) and park point | Captures and Windows 7 comparison prints |
| Rotary Y scale, and no park move on rotary and "Without Home" jobs | Captures |
| Ramp switches (`RS`) | A GL358 capture recorded in Open-GCCLaser; that file isn't in these tests |
| Stamp shoulder | Captures. Moved Adjusting bars were checked in Open-GCCLaser with a capture that isn't in these tests |
| Frequencies below 4 % speed, or PPI giving 300 or less | GL358's code only |
| Leaving out pens at 0 % | Our own choice. GL358 sends them as they are |
| The limits above, and refusing a reversed first row | Our own choice |

A pen at 0 % still appears in the job's table of 16 pens (as Open-GCCLaser does), but it is never
selected and nothing is drawn with it.

### What the capture test proves

`cargo test` reads each capture, keeps only what a driver would know (settings, drawn dots, cut points,
park point), encodes that, and compares every byte. It proves the job writing rules. It does not test how a
design is turned into dots and paths, which doesn't exist yet. Row trimming, padding and row direction
belong to that next stage.

The limit checks ignore the blank run-up at each end of a row, which may reach past the bed as GL358's
does. What the machine does when a run-up passes the right edge of its travel hasn't been tested.

## From SVG to cuts

`src/svg.rs` reads the design with [usvg](https://github.com/linebender/resvg), which resolves units,
transforms, styles and shapes. `src/cutjob.rs` places the cuts and makes the job. No file the SVG links
to is read.

| Rule | Known from |
|---|---|
| A cut goes to the pen with the nearest colour; the lower pen wins a tie | Open-GCCLaser's driver |
| White outlines burn nothing | Open-GCCLaser's driver |
| Cuts go pen by pen, and in drawing order within a pen (GL358's "Normal") | Open-GCCLaser's driver, from GL358's code |
| Home: the page's top-left is the home corner, plus the 491-dot X offset at 500 DPI | Captures and Windows 7 comparison prints |
| Defaults: pens at 50 % speed and power, PPI Auto, 500 DPI, Home | GL358 |
| Outlines up to 0.1 mm wide are cuts (`--cut-width`) | Our own choice |
| Inkscape hairlines (`-inkscape-stroke:hairline`) are cuts whatever their width | Our own choice |
| Points go to the nearest dot; curves stay within a quarter of a dot | Our own choice. A different program draws curves slightly differently, so jobs aren't byte-identical to CorelDRAW's |

Refused, because the cut would differ from the design: a dashed, gradient or pattern outline; an outline
inside a clip or mask; an outline crossing the page edge. Left out with a note: shapes wholly off the
page, wider outlines, fills, text and images.

A test draws three cut-only GL358 captures again as SVG and gets the same bytes.

## Decisions

- **Name:** Open-GCCLaser-Improved, public repository (2026-12-25).
- **Language:** Rust (2026-12-25). Runs on Windows, Linux and macOS.
- **SVG reading:** the usvg library, without its text support (2026-12-25).
- **License:** MIT, with a [NOTICE.md](../NOTICE.md) for GL358-derived material (2026-12-25).
- **Open:** which window toolkit to use for the preview.
- **Open:** whether 0.1 mm is the right default for "cut outlines up to N mm".

## First milestone (proposal)

Command-line only: `design.svg` to `job.prn`.
- SVG: hairline and thin strokes become cuts on the nearest pen. Then filled shapes, engraved with GL358's
  8×8 dither.
- Pens from a `.MER` file.
- Check: the same simple SVG gives the same job as Open-GCCLaser printing it from CorelDRAW, compared by
  shape, size, position and pen (a different program rounds curves slightly differently).
- Then serial sending behind an explicit option, and a small window with a preview.
