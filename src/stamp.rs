//! Stamp mode's shoulder: a power ramp along every edge of the burned area.
//!
//! Ported from `merc_stamp_shoulder()` in Open-GCCLaser. It matches GL358's four stamp captures.

/// GL358_MER.ini `[SHOULDER] LEVEL_1..16`, in percent.
pub const DEFAULT_CURVE: [u32; 16] = [
    0, 6, 13, 19, 26, 33, 39, 46, 53, 59, 66, 73, 79, 86, 93, 100,
];

/// A row of one level per dot; byte `i` is at x = `left + i`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LevelRow {
    pub y: i32,
    pub left: i32,
    pub levels: Vec<u8>,
}

/// Lower the power of every burned dot within `N = floor(pitch in dots) - 1` of an unburned one
/// (8-neighbour steps). Rows must be sorted by Y; returns false, changing nothing, if they aren't.
pub fn shoulder(
    rows: &mut [LevelRow],
    pitch_um: u32,
    dpi: u32,
    full: u8,
    curve: &[u32; 16],
) -> bool {
    let p = (u64::from(pitch_um) * u64::from(dpi) / 25_400) as usize; // whole dots
    let n = p.saturating_sub(1).min(254);
    if n < 1 || rows.is_empty() {
        return true;
    }
    if rows.windows(2).any(|w| w[1].y <= w[0].y) {
        return false;
    }
    let cap = n + 1;
    let level: Vec<u8> = (0..=n)
        .map(|k| (u32::from(full) * curve[(k * 14 / p + 1).min(15)] / 100) as u8)
        .collect();

    // Per row, the distance along the row to the nearest unburned dot.
    let along: Vec<Vec<usize>> = rows
        .iter()
        .map(|row| {
            let mut run = 0;
            let mut step = |v: u8| {
                run = if v == 0 { 0 } else { (run + 1).min(cap) };
                run
            };
            let mut h: Vec<usize> = row.levels.iter().map(|&v| step(v)).collect();
            let mut run = 0;
            for (i, &v) in row.levels.iter().enumerate().rev() {
                run = if v == 0 { 0 } else { (run + 1).min(cap) };
                h[i] = h[i].min(run);
            }
            h
        })
        .collect();

    // Chessboard distance: the smallest max(|dy|, distance along row y + dy).
    let ys: Vec<i32> = rows.iter().map(|r| r.y).collect();
    let lefts: Vec<i64> = rows.iter().map(|r| i64::from(r.left)).collect();
    for i in 0..rows.len() {
        for x in 0..rows[i].levels.len() {
            if rows[i].levels[x] == 0 {
                continue;
            }
            let mut d = along[i][x];
            let mut dy = 1;
            while dy < d {
                for sign in [-1, 1] {
                    let other = ys.binary_search(&(ys[i] + sign * dy as i32));
                    let h = other.map_or(0, |j| {
                        let xo = lefts[i] + x as i64 - lefts[j];
                        usize::try_from(xo)
                            .ok()
                            .and_then(|xo| along[j].get(xo))
                            .copied()
                            .unwrap_or(0)
                    });
                    d = d.min(h.max(dy));
                }
                dy += 1;
            }
            if d <= n {
                rows[i].levels[x] = level[d];
            }
        }
    }
    true
}
