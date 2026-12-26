//! Recovers a [`Job`] from a GL358 capture, keeping only what a driver knows before writing:
//! settings, the drawn bytes of each row, and cuts as absolute points.
//! Start move, run-up, packing, row reversal, head moves, frequencies and the end move are left to the
//! encoder, so re-encoding the result byte for byte checks those rules.
//!
//! Ported from `extract()` in Open-GCCLaser's `tools/merctest/mercref.py`, plus the Ramp bits.

use crate::decode::{self, DecodeError, Token};
use crate::encoder::{
    Depth, Job, PENS, Path, Pen, Position, Row, default_park, emit, runway_bytes,
};

fn error<T>(message: &str) -> Result<T, DecodeError> {
    Err(DecodeError(message.into()))
}

pub fn job_from_capture(data: &[u8]) -> Result<Job, DecodeError> {
    let stream = decode::interpret(data)?;
    let tokens = decode::parse(data)?;
    if stream.pens.len() != PENS || stream.dpi == 0 || stream.dpi > 10_000 {
        return error("not a Mercury job: it needs 16 pens and a DPI");
    }
    let ramp = stream.ramp_mask.unwrap_or(0xffff);
    let mut job = Job {
        name: stream.name.clone(),
        ppi: stream.ppi,
        dpi: stream.dpi,
        rotary_scale: stream.scale_y,
        ..Job::default()
    };
    for (i, (pen, &(speed, power))) in job.pens.iter_mut().zip(&stream.pens).enumerate() {
        *pen = Pen {
            speed,
            power,
            ramp: ramp & (1 << i) != 0,
        };
    }
    if job.pens[0].speed > 1000 {
        return error("pen 1's speed is out of range");
    }

    let first_pen = tokens.iter().find_map(|t| match t {
        Token::Hpgl(c, a) if c == "SP" => a.first()?.parse::<u8>().ok(),
        _ => None,
    });
    if let Some(pen) = first_pen {
        job.raster_pen = pen;
        job.vector_pen0 = Some(pen);
    }

    if let Some(first) = stream.rows.first() {
        job.depth = if first.levels {
            Depth::Levels
        } else {
            Depth::Mono
        };
        job.vector_pen0 = None;
        let pad = runway_bytes(job.pens[0].speed, job.dpi, job.depth);
        for row in &stream.rows {
            let mut ltr = row.data.clone();
            if row.reverse {
                ltr.reverse();
                if !row.levels {
                    ltr.iter_mut().for_each(|b| *b = b.reverse_bits());
                }
            }
            if ltr.len() < 2 * pad {
                return error("a row is shorter than its run-up");
            }
            let px = row.dots() as i32;
            job.rows.push(Row {
                y: row.y,
                left: if row.reverse { row.x - px } else { row.x },
                reverse: row.reverse,
                pen: row.pen,
                data: ltr[pad..ltr.len() - pad].to_vec(),
            });
        }
    }
    // The stream's own head position is one dot left of GL358's in cut-only jobs.
    let dx = i32::from(job.rows.is_empty());
    job.paths = stream
        .paths
        .iter()
        .map(|(pen, points)| Path {
            pen: *pen,
            points: points.iter().map(|&(x, y)| (x + dx, y)).collect(),
        })
        .collect();

    let has_park = matches!(
        tokens.as_slice(),
        [.., Token::Hpgl(a, args), Token::Hpgl(b, _)] if a == "PR" && args.len() == 2 && b == "PG"
    );
    job.position = if !stream.absolute {
        Position::Relative
    } else if job.rotary_scale.is_some() {
        // A rotary job is a Home job that never parks.
        Position::Home {
            park: default_park(job.dpi),
        }
    } else if !has_park {
        Position::HomeNoPark
    } else {
        // Park point = where the head is before the end move, plus that move.
        let (_, head) = emit(&Job {
            position: Position::HomeNoPark,
            ..job.clone()
        });
        let Token::Hpgl(_, args) = &tokens[tokens.len() - 2] else {
            return error("no park move");
        };
        let n = |s: &String| s.parse::<i32>().map_err(|_| DecodeError("bad park".into()));
        let park = (
            head.0.saturating_add(n(&args[0])?),
            head.1.saturating_add(n(&args[1])?),
        );
        Position::Home { park }
    };
    Ok(job)
}
