# Open-GCCLaser-Improved

A standalone job sender for the **GCC Mercury LaserPro I** CO2 laser: open a design (SVG first, then
images, later PDF), preview it, and send it straight to the laser. No printer driver, no driver
certificate, and not tied to Windows.

It builds on [Open-GCCLaser](https://github.com/nreed97/Open-GCCLaser), the printer driver that
reproduces GCC's GL358 output. That project stays as it is.

## What works today

**It can't open a design or send to a laser yet.** What exists is the core that writes the job files:

- The job encoder, in Rust, which rebuilds all 20 GL358 captures in `tests/` byte for byte.
- Limit checks on power, speed, PPI, DPI and the bed, and pens at 0 % power are left out.
- A job file reader with warnings and a PNG preview.

## Trying it

Install [Rust](https://rustup.rs), then in this folder:

```
cargo test                                                run every check, including the captures
cargo run --release -- check FILE.prn --png preview.png   describe a job file and draw it
cargo run --release -- rebuild FILE.prn                   re-encode a GL358 capture and compare
```

None of these opens a serial port, parallel port or printer.

Design notes and how each rule is known: [docs/DESIGN.md](docs/DESIGN.md).

MIT licensed; see [NOTICE.md](NOTICE.md) for what that doesn't cover.

> Not affiliated with or endorsed by GCC (Great Computer Corp.). GCC, LaserPro and Mercury are GCC's
> trademarks, used here only to say which machine this works with.
