//! Command line for looking at job files. It reads and writes files only; it never opens a port.

use std::process::ExitCode;

use open_gcclaser::decode::{self, Stream};
use open_gcclaser::{capture, encode, encoder, limits, preview};

const USAGE: &str = "\
gcclaser: look at GCC Mercury LaserPro job files (.prn). Nothing is ever sent to the laser.

  gcclaser check FILE.prn [--png OUT.png]   describe the job and warn about anything unsafe
  gcclaser rebuild FILE.prn...              re-encode GL358 captures and compare byte for byte";

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let args: Vec<&str> = args.iter().map(String::as_str).collect();
    let result = match args.as_slice() {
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
