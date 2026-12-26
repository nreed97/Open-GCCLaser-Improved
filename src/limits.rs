//! Refuses a job with a value the machine shouldn't be sent. Runs before anything is encoded.

use std::fmt;

use crate::encoder::{Depth, Job, LEN_MAX_MM, PENS, Position};

/// Bed size in 0.001 mm.
pub const BED_W_UM: i64 = 635_000;
pub const BED_H_UM: i64 = 458_000;
/// GL358's default `OFFSET`, part of the Home X offset.
const HOME_OFFSET_UM: i64 = 1000;
/// Highest power level in an 8-bit row (100 %).
pub const LEVEL_MAX: u8 = 199;
const COORD_MAX: i32 = 1_000_000;

#[derive(Debug, Clone, PartialEq)]
pub enum LimitError {
    Power {
        pen: usize,
        power: u32,
    },
    Speed {
        pen: usize,
        speed: u32,
    },
    Ppi(u32),
    Dpi(u32),
    PenNumber(u8),
    Name,
    EmptyPath,
    FirstRowReversed,
    Level(u8),
    RowTooLong(usize),
    Coordinate(i32),
    OutsideBed {
        what: &'static str,
        low_mm: f64,
        high_mm: f64,
        limit_mm: f64,
    },
    Park {
        x: i32,
        y: i32,
    },
    RotaryScale,
    NothingToBurn {
        left_out: Vec<u8>,
    },
}

impl fmt::Display for LimitError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        use LimitError::*;
        match self {
            Power { pen, power } => write!(f, "pen {pen}: power {power} % is outside 0-100 %"),
            Speed { pen, speed } => write!(
                f,
                "pen {pen}: speed {} % is outside 0.1-100 %",
                f64::from(*speed) / 10.0
            ),
            Ppi(ppi) => write!(f, "PPI {ppi} is neither Auto nor 30-1500"),
            Dpi(dpi) => write!(f, "{dpi} DPI is outside 200-1000"),
            PenNumber(pen) => write!(f, "there is no pen {pen}; pens are 1-16"),
            Name => write!(
                f,
                "the job name must be at most 127 printable Latin-1 characters"
            ),
            EmptyPath => write!(f, "a cut has no points"),
            FirstRowReversed => write!(f, "the first raster row must run left to right"),
            Level(level) => write!(f, "power level {level} is above {LEVEL_MAX} (100 %)"),
            RowTooLong(n) => write!(f, "a raster row of {n} bytes is longer than 65535"),
            Coordinate(v) => write!(f, "coordinate {v} is far outside any bed"),
            OutsideBed {
                what,
                low_mm,
                high_mm,
                limit_mm,
            } => write!(
                f,
                "the job leaves the bed: {what} runs from {low_mm:.1} to {high_mm:.1} mm, \
                 the limit is {limit_mm:.1} mm"
            ),
            Park { x, y } => write!(f, "park point ({x}, {y}) is outside the machine's travel"),
            RotaryScale => write!(f, "the rotary scale must not be 0"),
            NothingToBurn { left_out } if left_out.is_empty() => write!(f, "nothing to burn"),
            NothingToBurn { left_out } => write!(
                f,
                "nothing to burn: everything uses a pen at 0 % power (pen {left_out:?})"
            ),
        }
    }
}

impl std::error::Error for LimitError {}

/// Dots in `um` micrometres at `dpi`, truncated.
fn dots(um: i64, dpi: u32) -> i64 {
    um * i64::from(dpi) / 25_400
}

/// What a Home job adds to every X: `LEN_MAX` mm plus `OFFSET`, each truncated to dots
/// (245, 491 and 983 dots at 250, 500 and 1000 DPI).
pub fn home_offset_x(dpi: u32) -> i64 {
    dots(LEN_MAX_MM * 1000, dpi) + dots(HOME_OFFSET_UM, dpi)
}

/// Everything that doesn't depend on which pens end up drawing.
pub fn check_settings(job: &Job) -> Result<(), LimitError> {
    for (i, pen) in job.pens.iter().enumerate() {
        if pen.power > 100 {
            return Err(LimitError::Power {
                pen: i + 1,
                power: pen.power,
            });
        }
        if !(1..=1000).contains(&pen.speed) {
            return Err(LimitError::Speed {
                pen: i + 1,
                speed: pen.speed,
            });
        }
    }
    if let Some(ppi) = job.ppi.filter(|p| !(30..=1500).contains(p)) {
        return Err(LimitError::Ppi(ppi));
    }
    if !(200..=1000).contains(&job.dpi) {
        return Err(LimitError::Dpi(job.dpi));
    }
    let printable = |c: char| matches!(c, ' '..='~' | '\u{a0}'..='\u{ff}');
    if job.name.chars().count() > 127 || !job.name.chars().all(printable) {
        return Err(LimitError::Name);
    }
    if job.rotary_scale == Some(0) {
        return Err(LimitError::RotaryScale);
    }
    let pens = job
        .rows
        .iter()
        .map(|r| r.pen)
        .chain(job.paths.iter().map(|p| p.pen))
        .chain([job.raster_pen])
        .chain(job.vector_pen0);
    for pen in pens {
        if pen == 0 || usize::from(pen) > PENS {
            return Err(LimitError::PenNumber(pen));
        }
    }
    if job.paths.iter().any(|p| p.points.is_empty()) {
        return Err(LimitError::EmptyPath);
    }
    if job.rows.first().is_some_and(|r| r.reverse) {
        return Err(LimitError::FirstRowReversed);
    }
    let coords = job
        .paths
        .iter()
        .flat_map(|p| p.points.iter().flat_map(|&(x, y)| [x, y]))
        .chain(job.rows.iter().flat_map(|r| [r.left, r.y]));
    for v in coords {
        if !(-COORD_MAX..=COORD_MAX).contains(&v) {
            return Err(LimitError::Coordinate(v));
        }
    }
    for row in &job.rows {
        if job.depth == Depth::Levels
            && let Some(&level) = row.data.iter().find(|&&l| l > LEVEL_MAX)
        {
            return Err(LimitError::Level(level));
        }
    }
    Ok(())
}

/// First and last burned dot of a row, counted from the start of its data.
fn burned(data: &[u8], depth: Depth) -> Option<(i64, i64)> {
    let first = data.iter().position(|&b| b != 0)?;
    let last = data.iter().rposition(|&b| b != 0)?;
    Some(match depth {
        Depth::Levels => (first as i64, last as i64 + 1),
        Depth::Mono => (
            first as i64 * 8 + i64::from(data[first].leading_zeros()),
            last as i64 * 8 + 8 - i64::from(data[last].trailing_zeros()),
        ),
    })
}

/// Box around everything that burns: (x0, x1, y0, y1) in job dots.
fn burned_box(job: &Job, pad_px: i64) -> Option<(i64, i64, i64, i64)> {
    let rows = job.rows.iter().filter_map(|r| {
        let (a, b) = burned(&r.data, job.depth)?;
        let left = i64::from(r.left) + pad_px;
        Some((left + a, left + b, i64::from(r.y), i64::from(r.y)))
    });
    let points = job.paths.iter().flat_map(|p| &p.points).map(|&(x, y)| {
        let (x, y) = (i64::from(x), i64::from(y));
        (x, x, y, y)
    });
    rows.chain(points)
        .reduce(|a, b| (a.0.min(b.0), a.1.max(b.1), a.2.min(b.2), a.3.max(b.3)))
}

/// Everything burned must be on the bed. The blank run-up may reach past it, as GL358's does.
pub fn check_extent(job: &Job) -> Result<(), LimitError> {
    let pad = if job.runway {
        crate::encoder::runway_bytes(job.pens[0].speed, job.dpi, job.depth)
    } else {
        0
    };
    for row in &job.rows {
        let total = row.data.len() + 2 * pad;
        if total > 0xffff {
            return Err(LimitError::RowTooLong(total));
        }
    }
    let Some((x0, x1, y0, y1)) = burned_box(job, (pad * 8 / job.depth.bits()) as i64) else {
        return Err(LimitError::NothingToBurn {
            left_out: Vec::new(),
        });
    };
    let dpi = job.dpi;
    let mm = |d: i64| d as f64 * 25.4 / f64::from(dpi);
    let bed_w = dots(BED_W_UM, dpi);
    // With the rotary attachment, Y goes round the cylinder: its circumference is the limit.
    let height = match job.rotary_scale {
        Some(scale) => {
            let diameter_um = (i64::from(scale) + 1) * 88_973 / i64::from(dpi);
            dots(diameter_um * 31_416 / 10_000, dpi)
        }
        None => dots(BED_H_UM, dpi),
    };
    let home = job.position != Position::Relative;
    // Home jobs have a fixed origin. Otherwise the origin is wherever the head is, so only the
    // size and the distance from the head can be checked.
    let (min_x, max_x, min_y, max_y) = if home {
        // The rotary attachment has its own offset in place of OFFSET, 0 by default.
        let low = if job.rotary_scale.is_some() {
            dots(LEN_MAX_MM * 1000, dpi)
        } else {
            home_offset_x(dpi)
        };
        (low, home_offset_x(dpi) + bed_w, 0, height)
    } else {
        (-bed_w, bed_w, -height, height)
    };
    let outside = |what, low: i64, high: i64, base: i64, limit: i64| LimitError::OutsideBed {
        what,
        low_mm: mm(low - base),
        high_mm: mm(high - base),
        limit_mm: mm(limit),
    };
    let base_x = if home { min_x } else { 0 };
    if x0 < min_x || x1 > max_x || x1 - x0 > bed_w {
        return Err(outside("X", x0, x1, base_x, bed_w));
    }
    if y0 < min_y || y1 > max_y || y1 - y0 > height {
        return Err(outside("Y", y0, y1, 0, height));
    }
    if let Position::Home { park: (x, y) } = job.position
        && (i64::from(x) < 0 || i64::from(x) > max_x || i64::from(y) < 0 || i64::from(y) > height)
    {
        return Err(LimitError::Park { x, y });
    }
    Ok(())
}
