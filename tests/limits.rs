//! What the encoder refuses or leaves out.

use open_gcclaser::decode::interpret;
use open_gcclaser::{Job, LimitError, Path, Position, Row, encode};

/// A 20 mm square cut with pen 2, well inside the bed (Home X offset is 491 dots at 500 DPI).
fn square() -> Job {
    Job {
        paths: vec![Path {
            pen: 2,
            points: vec![
                (1000, 100),
                (1394, 100),
                (1394, 494),
                (1000, 494),
                (1000, 100),
            ],
        }],
        ..Job::default()
    }
}

fn row(pen: u8, y: i32, reverse: bool) -> Row {
    Row {
        y,
        left: 900,
        reverse,
        pen,
        data: vec![0xff; 4],
    }
}

fn refused(change: impl FnOnce(&mut Job)) -> LimitError {
    let mut job = square();
    change(&mut job);
    encode(&job).expect_err("should have been refused")
}

#[test]
fn a_good_job_is_encoded() {
    let out = encode(&square()).unwrap();
    assert!(out.left_out.is_empty());
    let sent = interpret(&out.bytes).unwrap();
    assert_eq!(sent.paths.len(), 1);
    assert_eq!(sent.paths[0].0, 2);
}

#[test]
fn settings_out_of_range_are_refused() {
    use LimitError as E;
    assert_eq!(
        refused(|j| j.pens[1].power = 101),
        E::Power { pen: 2, power: 101 }
    );
    assert_eq!(
        refused(|j| j.pens[1].speed = 0),
        E::Speed { pen: 2, speed: 0 }
    );
    assert_eq!(
        refused(|j| j.pens[15].speed = 1001),
        E::Speed {
            pen: 16,
            speed: 1001
        }
    );
    assert_eq!(refused(|j| j.ppi = Some(29)), E::Ppi(29));
    assert_eq!(refused(|j| j.ppi = Some(1501)), E::Ppi(1501));
    assert_eq!(refused(|j| j.dpi = 1200), E::Dpi(1200));
    assert_eq!(refused(|j| j.paths[0].pen = 17), E::PenNumber(17));
    assert_eq!(refused(|j| j.name = "a\x1bIN;".into()), E::Name);
}

#[test]
fn anything_off_the_bed_is_refused() {
    let outside = |e| matches!(e, LimitError::OutsideBed { .. });
    // The bed is 12500 x 9015 dots at 500 DPI, and Home adds 491 to X.
    assert!(outside(refused(|j| j.paths[0].points[1].0 = 491 + 12501)));
    assert!(outside(refused(|j| j.paths[0].points[1].0 = 490)));
    assert!(outside(refused(|j| j.paths[0].points[1].1 = -1)));
    assert!(outside(refused(|j| j.paths[0].points[1].1 = 9016)));
    // Relative jobs have no known origin, but cannot be bigger than the bed.
    assert!(outside(refused(|j| {
        j.position = Position::Relative;
        j.paths[0].points[0].0 = -6300;
        j.paths[0].points[1].0 = 6300;
    })));
    assert!(matches!(
        refused(|j| j.position = Position::Home { park: (13000, 1) }),
        LimitError::Park { .. }
    ));
}

#[test]
fn a_pen_at_zero_power_draws_nothing() {
    let mut job = square();
    job.pens[0].power = 0;
    job.rows = vec![row(1, 10, false), row(3, 11, true)];
    job.paths.push(Path {
        pen: 1,
        points: vec![(2000, 10), (2100, 10)],
    });
    let out = encode(&job).unwrap();
    assert_eq!(out.left_out, [1]);
    let sent = interpret(&out.bytes).unwrap();
    assert!(sent.rows.iter().all(|r| r.pen == 3));
    assert_eq!(sent.rows.len(), 1);
    assert!(sent.paths.iter().all(|p| p.0 == 2));
    assert!(!String::from_utf8_lossy(&out.bytes).contains("SP1;"));
    // The row that is now first runs left to right, from where it should.
    assert!(!sent.rows[0].reverse);
}

#[test]
fn a_job_with_only_zero_power_is_refused() {
    assert_eq!(
        refused(|j| j.pens[1].power = 0),
        LimitError::NothingToBurn { left_out: vec![2] }
    );
    assert_eq!(
        refused(|j| j.paths.clear()),
        LimitError::NothingToBurn { left_out: vec![] }
    );
}

#[test]
fn the_first_row_must_run_left_to_right() {
    assert_eq!(
        refused(|j| j.rows = vec![row(1, 10, true)]),
        LimitError::FirstRowReversed
    );
}
