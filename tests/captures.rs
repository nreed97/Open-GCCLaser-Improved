//! Every GL358 capture must be rebuilt byte for byte. A difference is a bug in the encoder;
//! never change a capture to make this pass.

use std::path::{Path, PathBuf};

use open_gcclaser::capture::job_from_capture;
use open_gcclaser::decode::interpret;
use open_gcclaser::stamp::{DEFAULT_CURVE, LevelRow, shoulder};
use open_gcclaser::{Depth, Job, encode};

fn tests_dir() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("tests")
}

fn captures() -> Vec<PathBuf> {
    let mut files: Vec<PathBuf> = [
        "golden",
        "rotary",
        "phase3/win7-compare",
        "phase3/win7-grey",
    ]
    .iter()
    .flat_map(|dir| std::fs::read_dir(tests_dir().join(dir)).unwrap())
    .map(|entry| entry.unwrap().path())
    .filter(|path| path.extension().is_some_and(|e| e == "prn"))
    .collect();
    files.sort();
    files
}

fn difference(job: &Job, data: &[u8]) -> Option<String> {
    let out = match encode(job) {
        Ok(out) => out.bytes,
        Err(e) => return Some(format!("refused: {e}")),
    };
    if out == data {
        return None;
    }
    let at = out.iter().zip(data).take_while(|(a, b)| a == b).count();
    let around = |d: &[u8]| {
        String::from_utf8_lossy(&d[at.saturating_sub(30).min(d.len())..(at + 30).min(d.len())])
            .escape_debug()
            .to_string()
    };
    Some(format!(
        "differs at byte {at}\n  capture: {}\n  ours:    {}",
        around(data),
        around(&out)
    ))
}

#[test]
fn every_capture_is_rebuilt_byte_for_byte() {
    let files = captures();
    // 15 flat-bed and 3 rotary captures, plus GL358's two from the Windows 7 comparisons.
    assert_eq!(files.len(), 20, "captures are missing or new: {files:?}");
    let mut failures = Vec::new();
    for file in files {
        let data = std::fs::read(&file).unwrap();
        let name = file.file_name().unwrap().to_string_lossy().into_owned();
        let job = job_from_capture(&data).unwrap_or_else(|e| panic!("{name}: {e}"));
        match difference(&job, &data) {
            None => println!("MATCH  {name}  {} bytes", data.len()),
            Some(why) => failures.push(format!("{name}: {why}")),
        }
    }
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}

/// Flatten each stamp capture to full power, ramp the edges again, and compare.
#[test]
fn stamp_shoulder_matches_the_captures() {
    for (name, pitch_um) in [
        ("1.5x1.5CuttingTest-stamp", 300),
        ("1.5x1.5CuttingTest-stamp-1mm", 1000),
        ("1.5x1.5CuttingTest-stamp1", 300),
        ("1.5x1.5CuttingTest-stamp100", 300),
    ] {
        let data = std::fs::read(tests_dir().join(format!("golden/{name}.prn"))).unwrap();
        let mut job = job_from_capture(&data).unwrap();
        assert_eq!(job.depth, Depth::Levels);
        let full = *job.rows.iter().flat_map(|r| &r.data).max().unwrap();
        let mut rows: Vec<LevelRow> = job
            .rows
            .iter()
            .map(|r| LevelRow {
                y: r.y,
                left: r.left,
                levels: r
                    .data
                    .iter()
                    .map(|&v| if v == 0 { 0 } else { full })
                    .collect(),
            })
            .collect();
        // `left` includes the run-up, which is the same for every row, so distances are unchanged.
        assert!(shoulder(&mut rows, pitch_um, job.dpi, full, &DEFAULT_CURVE));
        for (row, ramped) in job.rows.iter_mut().zip(rows) {
            row.data = ramped.levels;
        }
        if let Some(why) = difference(&job, &data) {
            panic!("{name}: {why}");
        }
    }
}

#[test]
fn damaged_files_are_errors_not_crashes() {
    let data = std::fs::read(tests_dir().join("golden/1.5x1.5CuttingTest-6.prn")).unwrap();
    for end in (0..data.len()).step_by(7) {
        let _ = interpret(&data[..end]);
        let _ = job_from_capture(&data[..end]);
    }
    for at in (0..data.len()).step_by(101) {
        for byte in [0, 0x1b, b';', b'9', 0xff] {
            let mut bad = data.clone();
            bad[at] = byte;
            let _ = job_from_capture(&bad);
        }
    }
}
