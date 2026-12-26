//! Writes the Mercury stream: HP-GL/2 with PCL-style raster rows inside.
//!
//! Ported from Open-GCCLaser's `src/gcc/merc.c` and `tools/merctest/mercref.py`. All arithmetic is
//! integer and truncating, as in GL358. Unless a comment says otherwise, a rule here is checked byte
//! for byte against the GL358 captures in `tests/`.
//!
//! All coordinates are dots at the job DPI, with Y going down, relative to the job origin (Home:
//! the machine origin, so X includes the Home offset; otherwise the head's position at job start).

use std::io::Write as _;

use crate::limits::{self, LimitError};

pub const PENS: usize = 16;

/// Machine values from GL358_MER.ini `[MACHINE]`.
pub const SPEED_MAX_MM_S: i64 = 1067;
const ACC_G: i64 = 3;
const LEN_MIN_MM: i64 = 3;
pub const LEN_MAX_MM: i64 = 24;
/// Pulse frequencies when PPI is Auto: MAX_FREQ_RAST, MAX_FREQ_VECT, MIN_FREQ.
const AUTO_FREQS: (i64, i64, i64) = (200, 200, 4300);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Pen {
    /// Speed in 0.1 % units, 1..=1000 (the `VS` value).
    pub speed: u32,
    /// Power in percent, 0..=100 (`FS`). 0 means the pen is off.
    pub power: u32,
    /// The Ramp switch (one bit of `RS`). On by default.
    pub ramp: bool,
}

impl Default for Pen {
    fn default() -> Self {
        Pen {
            speed: 500,
            power: 50,
            ramp: true,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Depth {
    /// `ESC%A`: one bit per dot, most significant bit first, 1 = fire.
    #[default]
    Mono,
    /// `ESC%D`: one power level (0..=199) per dot. Used by 3D and Stamp.
    Levels,
}

impl Depth {
    pub fn bits(self) -> usize {
        match self {
            Depth::Mono => 1,
            Depth::Levels => 8,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Position {
    /// Start with an absolute move, end by parking at this point.
    Home { park: (i32, i32) },
    /// Home "Without Home": absolute start, no park move.
    HomeNoPark,
    /// Relative and Center: start relative to the head, return to the origin.
    Relative,
}

/// One raster row, as the renderer hands it over.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Row {
    pub y: i32,
    /// X of the first dot of the run-up, which is left of `data`.
    pub left: i32,
    /// Burn right to left.
    pub reverse: bool,
    pub pen: u8,
    /// The drawn bytes, left to right, without the run-up.
    pub data: Vec<u8>,
}

/// One cut: a polyline drawn with one pen.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Path {
    pub pen: u8,
    pub points: Vec<(i32, i32)>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Job {
    /// `ESC%N` job name, Latin-1.
    pub name: String,
    pub pens: [Pen; PENS],
    /// `None` is Auto.
    pub ppi: Option<u32>,
    pub dpi: u32,
    pub position: Position,
    /// Rotary attachment: the Y value of `SC` (see [`rotary_scale`]). A rotary Home job never parks.
    pub rotary_scale: Option<u32>,
    pub depth: Depth,
    /// Rows in burn order. The first one must run left to right.
    pub rows: Vec<Row>,
    pub paths: Vec<Path>,
    /// Pen selected before the raster block.
    pub raster_pen: u8,
    /// Cut-only jobs: pen selected before `ESC%E`. `None` takes the first path's pen.
    pub vector_pen0: Option<u8>,
    /// GL358's "Use Acceleration Area": blank run-up at both ends of every row.
    pub runway: bool,
}

impl Default for Job {
    fn default() -> Self {
        Job {
            name: "Untitled".into(),
            pens: [Pen::default(); PENS],
            ppi: None,
            dpi: 500,
            position: Position::Home {
                park: default_park(500),
            },
            rotary_scale: None,
            depth: Depth::Mono,
            raster_pen: 1,
            vector_pen0: None,
            runway: true,
            rows: Vec::new(),
            paths: Vec::new(),
        }
    }
}

/// An encoded job.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Encoded {
    pub bytes: Vec<u8>,
    /// Pens at 0 % power whose rows or cuts were left out.
    pub left_out: Vec<u8>,
}

/// GL358's Home park point, RightTop: 659.94 mm, 0.05 mm, rounded to dots.
pub fn default_park(dpi: u32) -> (i32, i32) {
    let dots = |hundredths: i64| ((hundredths * i64::from(dpi) + 1270) / 2540) as i32;
    (dots(65994), dots(5))
}

/// Blank bytes at each end of a raster row, so the head is at speed before the first dot.
/// `speed` is pen 1's.
pub fn runway_bytes(speed: u32, dpi: u32, depth: Depth) -> usize {
    let v = SPEED_MAX_MM_S * i64::from(speed) / 1000; // mm/s
    let mm = (v * v * 10 / (ACC_G * 19600) + 5) / 10 + 2;
    let mm = mm.clamp(LEN_MIN_MM, LEN_MAX_MM);
    let px = (mm * i64::from(dpi) * 1000 / 2540 + 5) / 10;
    ((px * depth.bits() as i64 + 7) >> 3) as usize
}

/// Pulse frequencies for `ESC*U..R`, `ESC*U..V` and `ESC*M..F`, from PPI and pen 1's speed.
pub fn frequencies(ppi: Option<u32>, speed: u32) -> (i64, i64, i64) {
    let Some(ppi) = ppi.filter(|p| (30..=1500).contains(p)).map(i64::from) else {
        return AUTO_FREQS;
    };
    let speed = i64::from(speed);
    if speed < 40 {
        return (600, 600, 600);
    }
    let v = 3_000_000 / speed / 42 * 1000 / ppi;
    let f = if v > 6000 {
        v
    } else if v <= 300 {
        3_000_000 / ((3_000_000 / v.max(1) * 1000 - 10_000_000) / 30_000 + 500)
    } else {
        6000
    };
    let r = if ppi < 500 {
        3_000_000 / speed / 42 * 1000 / 500
    } else {
        v
    };
    (r, v, f)
}

/// Rotary: the `SC` Y value for a cylinder of `diameter_um` (0.001 mm), rounded down, so an
/// 88.973 mm cylinder needs no scaling.
pub fn rotary_scale(diameter_um: u32, dpi: u32) -> u32 {
    (u64::from(diameter_um) * u64::from(dpi) / 88973) as u32
}

/// Compression mode 1: big-endian unpacked length, (count, byte) runs of at most 128, then `00 00`.
/// The caller has checked that `data` is at most 65535 bytes.
fn rle_row(data: &[u8]) -> Vec<u8> {
    let mut out = (data.len() as u16).to_be_bytes().to_vec();
    for run in data.chunk_by(|a, b| a == b) {
        for part in run.chunks(128) {
            out.push(part.len() as u8);
            out.push(part[0]);
        }
    }
    out.extend([0, 0]);
    out
}

/// Check the job's limits, leave out everything drawn with a pen at 0 % power, and encode it.
pub fn encode(job: &Job) -> Result<Encoded, LimitError> {
    limits::check_settings(job)?;
    let on = |pen: u8| job.pens[usize::from(pen) - 1].power > 0;

    // A pen at 0 % fires at what looks like full power on this machine, so it must never draw
    // or be selected. Our own rule; GL358 sends such a pen as it is.
    let mut job = job.clone();
    let mut left_out: Vec<u8> = job
        .rows
        .iter()
        .map(|r| r.pen)
        .chain(job.paths.iter().map(|p| p.pen))
        .filter(|&pen| !on(pen))
        .collect();
    left_out.sort_unstable();
    left_out.dedup();
    let first_row_was_dropped = job.rows.first().is_some_and(|r| !on(r.pen));
    job.rows.retain(|r| on(r.pen));
    job.paths.retain(|p| on(p.pen));
    if job.rows.is_empty() && job.paths.is_empty() {
        return Err(LimitError::NothingToBurn { left_out });
    }
    if let Some(row) = job.rows.first_mut() {
        // The head starts at the first row, so that row has to run left to right.
        if first_row_was_dropped {
            row.reverse = false;
        }
        if !on(job.raster_pen) {
            job.raster_pen = row.pen;
        }
    }
    if job.vector_pen0.is_some_and(|pen| !on(pen)) {
        job.vector_pen0 = None;
    }

    limits::check_extent(&job)?;
    Ok(Encoded {
        bytes: emit(&job).0,
        left_out,
    })
}

/// The stream for a job that has passed the checks, and where the head ends up before the end move.
pub(crate) fn emit(job: &Job) -> (Vec<u8>, (i32, i32)) {
    let mut o: Vec<u8> = b"\x1b%N".to_vec();
    // Latin-1: every char was checked to be below U+0100.
    o.extend(job.name.chars().map(|c| c as u32 as u8));
    // Writes into `o` cannot fail.
    macro_rules! put {
        ($($arg:tt)*) => {
            write!(o, $($arg)*).expect("writing to a Vec")
        };
    }
    put!("\x1bIN;");
    for pen in &job.pens {
        put!("VS{};FS{};", pen.speed, pen.power);
    }
    let ramp = job
        .pens
        .iter()
        .enumerate()
        .filter(|(_, p)| p.ramp)
        .fold(0u32, |mask, (i, _)| mask | 1 << i);
    let ppi = job.ppi.map_or("Auto".to_string(), |p| p.to_string());
    let scale_y = job.rotary_scale.unwrap_or(job.dpi);
    put!(
        "RS{ramp};PI{ppi};IP0,0,2032,2032;SC0,{},0,{scale_y};",
        job.dpi
    );

    let mv = match job.position {
        Position::Relative => "PR",
        _ => "PA",
    };
    // The head goes to the first row or cut, one dot short: the PR1,0 nudge makes up the dot.
    let (sx, sy) = match (job.rows.first(), job.paths.first()) {
        (Some(row), _) => (row.left - 1, row.y),
        (None, Some(path)) => (path.points[0].0 - 1, path.points[0].1),
        (None, None) => (0, 0),
    };
    if !job.rows.is_empty() {
        put!("{mv}{sx},{sy};SP{};PR1,0;", job.raster_pen);
    }
    // GL358 counts the PR1,0 nudge even in cut-only jobs, where it never sends it.
    let (mut hx, mut hy) = (sx + 1, sy);
    let (r, v, f) = frequencies(job.ppi, job.pens[0].speed);
    put!(
        "\x1b*t{}R;\x1b*U{r}R;\x1b*U{v}V;\x1b*M{f}F;\x1b*b1M;",
        job.dpi
    );

    if job.rows.is_empty() {
        let pen0 = job
            .vector_pen0
            .or(job.paths.first().map(|p| p.pen))
            .unwrap_or(1);
        put!("PU;{mv}{sx},{sy};SP{pen0};\x1b%E;");
    } else {
        let pad = if job.runway {
            runway_bytes(job.pens[0].speed, job.dpi, job.depth)
        } else {
            0
        };
        match job.depth {
            Depth::Mono => put!("\x1b%A;"),
            Depth::Levels => put!("\x1b%D;"),
        }
        let mut raster_pen = job.raster_pen;
        let mut prev_y = 0;
        for (k, row) in job.rows.iter().enumerate() {
            if row.pen != raster_pen {
                put!("SP{};", row.pen); // Manual Color Fill: the next pen's pass
                raster_pen = row.pen;
            }
            let mut data = vec![0; pad];
            data.extend_from_slice(&row.data);
            data.resize(data.len() + pad, 0);
            let px = (data.len() * 8 / job.depth.bits()) as i32;
            if k > 0 {
                // The first row starts wherever the head is.
                let tx = if row.reverse { row.left + px } else { row.left };
                put!("PR{},{};", tx - hx, row.y - prev_y);
                (hx, hy) = (tx, row.y);
            }
            if row.reverse {
                // Right-to-left rows are stored in travel order.
                data.reverse();
                if job.depth == Depth::Mono {
                    data.iter_mut().for_each(|b| *b = b.reverse_bits());
                }
            }
            let packed = rle_row(&data);
            put!("\x1b*b{}W", packed.len());
            o.extend(packed);
            let step = if row.reverse { -px } else { px };
            put!("PR{step},0;");
            hx += step;
            prev_y = row.y;
        }
        put!("\x1b%E;");
    }

    let mut current_pen = None;
    for path in &job.paths {
        let mut just_entered = false;
        if current_pen != Some(path.pen) {
            // `PR;` follows only the first SP after ESC%E.
            just_entered = current_pen.is_none();
            let pr = if just_entered { "PR;" } else { "" };
            put!("SP{};{pr}", path.pen);
            current_pen = Some(path.pen);
        }
        let (x0, y0) = path.points[0];
        if (x0, y0) != (hx, hy) {
            let pr = if just_entered { "" } else { "PR;" };
            put!("{pr}PU{},{};", x0 - hx, y0 - hy);
        }
        (hx, hy) = (x0, y0);
        for &(x, y) in &path.points[1..] {
            put!("PD{},{};", x - hx, y - hy);
            (hx, hy) = (x, y);
        }
    }
    if !job.paths.is_empty() {
        put!("PU;");
    }
    match job.position {
        Position::Home { .. } if job.rotary_scale.is_some() => {}
        Position::Home { park } => {
            put!("PR{},{};", park.0 - hx, park.1 - hy);
        }
        Position::HomeNoPark => {}
        Position::Relative => {
            put!("PR{},{};", -hx, -hy);
        }
    }
    put!("PG;");
    (o, (hx, hy))
}
