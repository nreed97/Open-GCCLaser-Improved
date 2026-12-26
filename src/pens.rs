//! GL358's default pen colours and which pen a colour belongs to.

use crate::encoder::PENS;

/// Pens 1-16 as red, green, blue (GL358_MER.ini `[PEN]`, as recorded in Open-GCCLaser).
pub const DEFAULT_COLORS: [(u8, u8, u8); PENS] = [
    (0, 0, 0),
    (255, 0, 0),
    (0, 255, 0),
    (255, 255, 0),
    (0, 0, 255),
    (255, 0, 255),
    (0, 255, 255),
    (255, 128, 128),
    (128, 255, 128),
    (255, 255, 128),
    (128, 128, 255),
    (255, 128, 255),
    (128, 255, 255),
    (128, 128, 128),
    (0, 128, 128),
    (128, 128, 0),
];

/// The pen (1-16) whose colour is closest; the lower number wins a tie. This is how GL358's driver
/// replacement chooses the pen for a cut.
pub fn nearest(r: u8, g: u8, b: u8) -> u8 {
    let square = |a: u8, b: u8| (i32::from(a) - i32::from(b)).pow(2);
    let distance = |c: &(u8, u8, u8)| square(r, c.0) + square(g, c.1) + square(b, c.2);
    let best = DEFAULT_COLORS
        .iter()
        .enumerate()
        .min_by_key(|(_, c)| distance(c))
        .map_or(0, |(i, _)| i);
    best as u8 + 1
}
