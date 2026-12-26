# Open-GCCLaser-Improved

A standalone job sender for the **GCC Mercury LaserPro I** CO2 laser: open a design (SVG first, then
images, later PDF), preview it, and send it straight to the laser. No printer driver, no driver
certificate, and not tied to Windows.

It builds on [Open-GCCLaser](https://github.com/nreed97/Open-GCCLaser), the printer driver that
reproduces GCC's GL358 output. That project stays as it is.

## What works today

**It turns an SVG's thin outlines into a cut job file. It doesn't engrave yet, and it doesn't send to
the laser:** you send the file yourself.

- `cut` reads an SVG and writes a `.prn` for the outlines up to 0.1 mm wide (and Inkscape hairlines).
  Each goes to the pen nearest its colour. Fills, wider outlines, text and images are left out, and the
  program says so.
- The job encoder rebuilds all 20 GL358 captures in `tests/` byte for byte.
- Limit checks on power, speed, PPI, DPI and the bed. A pen at 0 % power is left out.
- A job file reader with warnings and a PNG preview.

## Trying it

Install [Rust](https://rustup.rs), then in this folder:

```
cargo run --release -- cut design.svg --pen 2=2,100 --png preview.png
                                                          red outlines at 2 % speed, 100 % power
cargo test                                                run every check, including the captures
cargo run --release -- check FILE.prn --png preview.png   describe a job file and draw it
cargo run --release -- rebuild FILE.prn                   re-encode a GL358 capture and compare
```

Run `cargo run --release` on its own to list every option. Without `--pen`, a pen is at 50 % speed and
50 % power, as in GL358. The page's top-left corner is the machine's home corner unless `--start` says
otherwise.

None of these opens a serial port, parallel port or printer.

Design notes and how each rule is known: [docs/DESIGN.md](docs/DESIGN.md).

MIT licensed; see [NOTICE.md](NOTICE.md) for what that doesn't cover.

> Not affiliated with or endorsed by GCC (Great Computer Corp.). GCC, LaserPro and Mercury are GCC's
> trademarks, used here only to say which machine this works with.
