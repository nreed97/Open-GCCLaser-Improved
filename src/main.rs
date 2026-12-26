//! Command line for making and looking at job files. It reads and writes files only; it never opens a port.

use std::process::ExitCode;

use open_gcclaser::cutjob::{self, Settings, Start};
use open_gcclaser::decode::{self, Stream};
use open_gcclaser::{capture, encode, encoder, limits, preview, svg};

/// Outlines up to this wide are cut unless --cut-width says otherwise. Our own choice.
const CUT_WIDTH_MM: f64 = 0.1;

const USAGE: &str = "\
gcclaser: make and look at GCC Mercury LaserPro job files (.prn). Nothing is ever sent to the laser.

  gcclaser cut DESIGN.svg [options]         make a job that cuts the design's thin outlines
      --pen N=SPEED,POWER   speed and power in %, e.g. --pen 2=2,100 (default 50,50)
      --cut-width MM        cut outlines up to this wide (default 0.1); Inkscape hairlines always
      --ppi auto|30-1500    default auto
      --dpi 200-1000        default 500
      --start home|nopark|relative
      -o OUT.prn            default: the design's name with .prn
      --png OUT.png         also draw a preview
  gcclaser check FILE.prn [--png OUT.png]   describe the job and warn about anything unsafe
  gcclaser rebuild FILE.prn...              re-encode GL358 captures and compare byte for byte";

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let args: Vec<&str> = args.iter().map(String::as_str).collect();
    let result = match args.as_slice() {
        ["cut", rest @ ..] => cut(rest).map(|()| true),
        ["check", file] => check(file, None),
        ["check", file, "--png", png] => check(file, Some(png)),
        ["rebuild", files @ ..] if !files.is_empty() => rebuild(files),
        _ => {
            eprintln!("{USAGE}");
            return ExitCode::from(2);
        }
    };
    match result {
        Ok(true) => ExitCode::SUCCESS,
        Ok(false) => ExitCode::FAILURE,
        Err(message) => {
            eprintln!("gcclaser: {message}");
            ExitCode::from(2)
        }
    }
}

fn read(file: &str) -> Result<Vec<u8>, String> {
    std::fs::read(file).map_err(|e| format!("{file}: {e}"))
}

fn warnings(data: &[u8], stream: &Stream) -> Vec<String> {
    let mut w = Vec::new();
    if stream.pens.len() != encoder::PENS {
        w.push(format!("expected 16 pens, found {}", stream.pens.len()));
    }
    let used: Vec<u8> = used_pens(stream);
    for &pen in &used {
        if stream
            .pens
            .get(usize::from(pen).wrapping_sub(1))
            .is_some_and(|p| p.1 == 0)
        {
            w.push(format!(
                "DANGER: pen {pen} draws at 0 % power, which fires at what looks like full power"
            ));
        }
    }
    if let (Some(freqs), Some(&(speed, _))) = (stream.freqs, stream.pens.first()) {
        let expected = encoder::frequencies(stream.ppi, speed);
        if freqs != expected {
            w.push(format!(
                "frequencies {freqs:?} differ from expected {expected:?}"
            ));
        }
    }
    // The same limits the encoder applies. A cut-only or rotary job is judged the same way.
    match capture::job_from_capture(data) {
        Ok(job) => {
            if let Err(e) = limits::check_settings(&job).and_then(|()| limits::check_extent(&job)) {
                w.push(e.to_string());
            }
        }
        Err(e) => w.push(e.to_string()),
    }
    w
}

fn used_pens(stream: &Stream) -> Vec<u8> {
    let mut used: Vec<u8> = stream
        .rows
        .iter()
        .map(|r| r.pen)
        .chain(stream.paths.iter().map(|p| p.0))
        .collect();
    used.sort_unstable();
    used.dedup();
    used
}

fn check(file: &str, png: Option<&str>) -> Result<bool, String> {
    let data = read(file)?;
    let stream = decode::interpret(&data).map_err(|e| format!("{file}: {e}"))?;
    let used = used_pens(&stream);
    println!("job       {:?}", stream.name);
    let ppi = stream.ppi.map_or("Auto".into(), |p| p.to_string());
    println!("dpi       {}   ppi {ppi}", stream.dpi);
    for &pen in &used {
        if let Some(&(speed, power)) = stream.pens.get(usize::from(pen).wrapping_sub(1)) {
            println!(
                "pen {pen:<5} speed {} %, power {power} %",
                f64::from(speed) / 10.0
            );
        }
    }
    let start = if stream.absolute {
        "Home (absolute)"
    } else {
        "relative to the head"
    };
    println!("start     {start}");
    let kind = if stream.rows.iter().any(|r| r.levels) {
        "8-bit (3D or Stamp)"
    } else {
        "1-bit"
    };
    println!("raster    {} rows, {kind}", stream.rows.len());
    let segments: usize = stream.paths.iter().map(|p| p.1.len() - 1).sum();
    println!(
        "cuts      {} paths, {segments} segments",
        stream.paths.len()
    );
    let found = warnings(&data, &stream);
    for w in &found {
        println!("WARNING   {w}");
    }
    if let Some(path) = png {
        std::fs::write(path, preview::render(&stream)?).map_err(|e| format!("{path}: {e}"))?;
        println!("preview   {path}");
    }
    Ok(found.is_empty())
}

fn rebuild(files: &[&str]) -> Result<bool, String> {
    let mut all = true;
    for file in files {
        let data = read(file)?;
        let job = capture::job_from_capture(&data).map_err(|e| format!("{file}: {e}"))?;
        match encode(&job) {
            Ok(out) if out.bytes == data => println!("MATCH  {file}  {} bytes", data.len()),
            Ok(out) => {
                let at = out
                    .bytes
                    .iter()
                    .zip(&data)
                    .take_while(|(a, b)| a == b)
                    .count();
                println!(
                    "DIFF   {file}  at byte {at} (ours {}, capture {} bytes)",
                    out.bytes.len(),
                    data.len()
                );
                all = false;
            }
            Err(e) => {
                println!("REFUSED  {file}  {e}");
                all = false;
            }
        }
    }
    Ok(all)
}

struct CutArgs<'a> {
    design: &'a str,
    out: Option<&'a str>,
    png: Option<&'a str>,
    cut_width: f64,
    settings: Settings,
}

fn cut_args<'a>(args: &[&'a str]) -> Result<CutArgs<'a>, String> {
    let mut design = None;
    let mut parsed = CutArgs {
        design: "",
        out: None,
        png: None,
        cut_width: CUT_WIDTH_MM,
        settings: Settings::default(),
    };
    let mut args = args.iter();
    while let Some(&arg) = args.next() {
        let mut value = || {
            args.next()
                .copied()
                .ok_or_else(|| format!("{arg} needs a value"))
        };
        match arg {
            "-o" => parsed.out = Some(value()?),
            "--png" => parsed.png = Some(value()?),
            "--pen" => set_pen(&mut parsed.settings, value()?)?,
            "--cut-width" => {
                let v = value()?;
                parsed.cut_width = v
                    .parse()
                    .ok()
                    .filter(|w: &f64| w.is_finite() && *w >= 0.0)
                    .ok_or_else(|| format!("--cut-width {v}: give a width in mm, 0 or more"))?;
            }
            "--ppi" => {
                let v = value()?;
                parsed.settings.ppi = if v.eq_ignore_ascii_case("auto") {
                    None
                } else {
                    Some(
                        v.parse()
                            .map_err(|_| format!("--ppi {v}: auto or 30-1500"))?,
                    )
                };
            }
            "--dpi" => {
                let v = value()?;
                parsed.settings.dpi = v.parse().map_err(|_| format!("--dpi {v}: 200-1000"))?;
            }
            "--start" => {
                parsed.settings.start = match value()? {
                    "home" => Start::Home,
                    "nopark" => Start::HomeNoPark,
                    "relative" => Start::Relative,
                    v => return Err(format!("--start {v}: home, nopark or relative")),
                };
            }
            _ if !arg.starts_with('-') && design.is_none() => design = Some(arg),
            _ => return Err(format!("don't know what to do with {arg:?}")),
        }
    }
    parsed.design = design.ok_or("cut needs a design file")?;
    Ok(parsed)
}

/// `N=SPEED,POWER`, both in percent. Nothing is rounded: speed takes one decimal, power none.
fn set_pen(settings: &mut Settings, text: &str) -> Result<(), String> {
    let bad = || format!("--pen {text}: write it as N=SPEED,POWER, for example 2=2,100");
    let (pen, rest) = text.split_once('=').ok_or_else(bad)?;
    let (speed, power) = rest.split_once(',').ok_or_else(bad)?;
    let pen: usize = pen.parse().map_err(|_| bad())?;
    if !(1..=encoder::PENS).contains(&pen) {
        return Err(format!("--pen {text}: pens are 1-16"));
    }
    let speed: f64 = speed.parse().map_err(|_| bad())?;
    let tenths = (speed * 10.0).round();
    if !(1.0..=1000.0).contains(&tenths) || (speed * 10.0 - tenths).abs() > 1e-9 {
        return Err(format!(
            "--pen {text}: speed must be 0.1-100 %, in steps of 0.1"
        ));
    }
    let power: u32 = power
        .parse()
        .ok()
        .filter(|p| *p <= 100)
        .ok_or_else(|| format!("--pen {text}: power must be a whole number, 0-100 %"))?;
    settings.pens[pen - 1].speed = tenths as u32;
    settings.pens[pen - 1].power = power;
    Ok(())
}

/// Only ever write a .prn or .png file: never something Windows would treat as a port or printer.
fn check_output(path: &str, extension: &str) -> Result<(), String> {
    let p = std::path::Path::new(path);
    let has_extension = p
        .extension()
        .is_some_and(|e| e.eq_ignore_ascii_case(extension));
    let stem = p
        .file_name()
        .and_then(|n| n.to_str())
        .and_then(|n| n.split('.').next())
        .unwrap_or("")
        .trim_end()
        .to_ascii_lowercase();
    let device = matches!(stem.as_str(), "con" | "prn" | "aux" | "nul")
        || ((stem.starts_with("com") || stem.starts_with("lpt"))
            && stem.len() == 4
            && stem.ends_with(|c: char| c.is_ascii_digit()));
    if !has_extension || device {
        return Err(format!(
            "{path}: the output must be an ordinary .{extension} file"
        ));
    }
    Ok(())
}

fn cut(args: &[&str]) -> Result<(), String> {
    let CutArgs {
        design: file,
        out,
        png,
        cut_width,
        mut settings,
    } = cut_args(args)?;
    let default_out = std::path::Path::new(file).with_extension("prn");
    let out = match out {
        Some(out) => out.to_string(),
        None => default_out.to_string_lossy().into_owned(),
    };
    check_output(&out, "prn")?;
    if let Some(png) = png {
        check_output(png, "png")?;
    }
    settings.name = job_name(file);

    let dpi = f64::from(settings.dpi.max(1));
    // Curves become straight segments that stay within a quarter of a dot.
    let design = svg::read(&read(file)?, cut_width, 0.25 * 25.4 / dpi)
        .map_err(|e| format!("{file}: {e}"))?;
    // Say what was left out even if that leaves nothing to cut.
    for note in &design.notes {
        println!("NOTE      {note}");
    }
    let built = cutjob::build(&design, &settings).map_err(|e| format!("{file}: {e}"))?;
    for note in &built.notes {
        println!("NOTE      {note}");
    }
    let encoded = encode(&built.job).map_err(|e| format!("{file}: {e}"))?;
    if !encoded.left_out.is_empty() {
        println!(
            "NOTE      pen(s) {:?} are at 0 % power: their outlines are left out",
            encoded.left_out
        );
    }
    std::fs::write(&out, &encoded.bytes).map_err(|e| format!("{out}: {e}"))?;
    summary(&design, &built.job, &settings);
    println!("wrote     {out}  ({} bytes)", encoded.bytes.len());
    if let Some(png) = png {
        let stream = decode::interpret(&encoded.bytes).map_err(|e| e.to_string())?;
        std::fs::write(png, preview::render(&stream)?).map_err(|e| format!("{png}: {e}"))?;
        println!("preview   {png}");
    }
    println!("Nothing was sent to the laser.");
    Ok(())
}

fn job_name(file: &str) -> String {
    std::path::Path::new(file)
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or("Untitled")
        .chars()
        .filter(|c| matches!(c, ' '..='~' | '\u{a0}'..='\u{ff}'))
        .take(127)
        .collect()
}

/// What the job will do, in millimetres on the page.
fn summary(design: &svg::Design, job: &encoder::Job, settings: &Settings) {
    let per_mm = f64::from(job.dpi) / 25.4;
    let home_x = match settings.start {
        Start::Relative => 0,
        _ => limits::home_offset_x(job.dpi),
    };
    let mm = |d: i64| d as f64 / per_mm;
    println!(
        "page      {:.1} x {:.1} mm",
        design.width_mm, design.height_mm
    );
    let start = match settings.start {
        Start::Home => "page corner at the machine's home corner, head parks afterwards",
        Start::HomeNoPark => "page corner at the machine's home corner, no park move",
        Start::Relative => "page corner wherever the head is",
    };
    println!("start     {start}");
    let ppi = job.ppi.map_or("Auto".into(), |p| p.to_string());
    println!("dpi       {}   ppi {ppi}", job.dpi);
    for (i, pen) in job.pens.iter().enumerate() {
        let number = i as u8 + 1;
        let paths: Vec<_> = job.paths.iter().filter(|p| p.pen == number).collect();
        if paths.is_empty() || pen.power == 0 {
            continue;
        }
        let closed = paths
            .iter()
            .filter(|p| p.points.len() > 2 && p.points.first() == p.points.last())
            .count();
        let length: f64 = paths
            .iter()
            .flat_map(|p| p.points.windows(2))
            .map(|w| f64::from(w[1].0 - w[0].0).hypot(f64::from(w[1].1 - w[0].1)))
            .sum();
        println!(
            "pen {number:<5} speed {} %, power {} %: {closed} closed and {} open shape(s), {:.0} mm of cutting",
            f64::from(pen.speed) / 10.0,
            pen.power,
            paths.len() - closed,
            length / per_mm
        );
    }
    let points = || {
        job.paths
            .iter()
            .filter(|p| job.pens[usize::from(p.pen) - 1].power > 0)
            .flat_map(|p| &p.points)
    };
    let range = |values: Vec<i64>| {
        let low = values.iter().copied().min().unwrap_or(0);
        let high = values.iter().copied().max().unwrap_or(0);
        (low, high)
    };
    let (x0, x1) = range(points().map(|p| i64::from(p.0) - home_x).collect());
    let (y0, y1) = range(points().map(|p| i64::from(p.1)).collect());
    let size = format!("{:.1} x {:.1} mm", mm(x1 - x0), mm(y1 - y0));
    println!(
        "cuts      {size}, {:.1} mm from the left of the page and {:.1} mm from the top",
        mm(x0),
        mm(y0)
    );
}
