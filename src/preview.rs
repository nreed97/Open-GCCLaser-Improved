//! A PNG picture of a decoded job. Written without a PNG library: 8-bit palette, stored blocks.

use crate::decode::Stream;

/// Refuse pictures bigger than this many pixels (the whole bed at 500 DPI is 113 million).
const MAX_PIXELS: i64 = 160_000_000;
const PAD: i64 = 10;
/// Grey 0..=255 are indexes 0..=255 minus the last five, which are the pen colours.
const PEN_COLOURS: [[u8; 3]; 5] = [
    [0, 0, 0],
    [220, 0, 0],
    [0, 160, 0],
    [200, 160, 0],
    [0, 0, 220],
];
const OTHER_PEN: [u8; 3] = [255, 0, 255];
const FIRST_PEN_INDEX: u8 = 250;
const WHITE: u8 = FIRST_PEN_INDEX - 1;

pub fn render(job: &Stream) -> Result<Vec<u8>, String> {
    let row_ends = job.rows.iter().flat_map(|r| {
        let end = i64::from(r.x)
            + if r.reverse {
                -(r.dots() as i64)
            } else {
                r.dots() as i64
            };
        [(i64::from(r.x), i64::from(r.y)), (end, i64::from(r.y))]
    });
    let points = job
        .paths
        .iter()
        .flat_map(|(_, p)| p.iter().map(|&(x, y)| (i64::from(x), i64::from(y))));
    let (x0, x1, y0, y1) = row_ends
        .chain(points)
        .map(|(x, y)| (x, x, y, y))
        .reduce(|a, b| (a.0.min(b.0), a.1.max(b.1), a.2.min(b.2), a.3.max(b.3)))
        .ok_or("nothing to draw")?;
    let (w, h) = (x1 - x0 + 2 * PAD + 1, y1 - y0 + 2 * PAD + 1);
    if w.saturating_mul(h) > MAX_PIXELS {
        return Err(format!("the picture would be {w} x {h} pixels"));
    }
    let (w, h) = (w as usize, h as usize);
    let mut image = vec![WHITE; w * h];
    let mut set = |x: i64, y: i64, index: u8| {
        let (x, y) = ((x - x0 + PAD) as usize, (y - y0 + PAD) as usize);
        if x < w && y < h {
            image[y * w + x] = index;
        }
    };
    for row in &job.rows {
        for (x, level) in row.burned() {
            set(x, i64::from(row.y), (255 - level).min(WHITE));
        }
    }
    for (pen, points) in &job.paths {
        let index = match *pen {
            1..=5 => FIRST_PEN_INDEX + pen - 1,
            _ => 255,
        };
        for pair in points.windows(2) {
            let (ax, ay) = (i64::from(pair[0].0), i64::from(pair[0].1));
            let (bx, by) = (i64::from(pair[1].0), i64::from(pair[1].1));
            let steps = (bx - ax).abs().max((by - ay).abs()).max(1);
            for s in 0..=steps {
                let x = ax + (bx - ax) * s / steps;
                let y = ay + (by - ay) * s / steps;
                for (ox, oy) in [(0, 0), (1, 0), (0, 1), (1, 1)] {
                    set(x + ox, y + oy, index);
                }
            }
        }
    }

    let mut palette = Vec::with_capacity(768);
    for i in 0..=255u8 {
        let rgb = match i {
            WHITE => [255; 3],
            255 => OTHER_PEN,
            FIRST_PEN_INDEX.. => PEN_COLOURS[usize::from(i - FIRST_PEN_INDEX)],
            _ => [i; 3],
        };
        palette.extend(rgb);
    }
    Ok(png(w, h, &palette, &image))
}

fn png(w: usize, h: usize, palette: &[u8], pixels: &[u8]) -> Vec<u8> {
    let mut header = Vec::new();
    header.extend((w as u32).to_be_bytes());
    header.extend((h as u32).to_be_bytes());
    header.extend([8, 3, 0, 0, 0]); // 8 bits, palette
    let mut raw = Vec::with_capacity((w + 1) * h);
    for row in pixels.chunks(w) {
        raw.push(0); // no filter
        raw.extend_from_slice(row);
    }
    let mut out = b"\x89PNG\r\n\x1a\n".to_vec();
    chunk(&mut out, b"IHDR", &header);
    chunk(&mut out, b"PLTE", palette);
    chunk(&mut out, b"IDAT", &zlib_stored(&raw));
    chunk(&mut out, b"IEND", &[]);
    out
}

fn chunk(out: &mut Vec<u8>, kind: &[u8; 4], data: &[u8]) {
    out.extend((data.len() as u32).to_be_bytes());
    let start = out.len();
    out.extend_from_slice(kind);
    out.extend_from_slice(data);
    let mut crc = !0u32;
    for &b in &out[start..] {
        crc ^= u32::from(b);
        for _ in 0..8 {
            crc = (crc >> 1) ^ (0xedb8_8320 & 0u32.wrapping_sub(crc & 1));
        }
    }
    out.extend((!crc).to_be_bytes());
}

fn zlib_stored(data: &[u8]) -> Vec<u8> {
    let mut out = vec![0x78, 0x01];
    let mut blocks = data.chunks(0xffff).peekable();
    while let Some(block) = blocks.next() {
        out.push(u8::from(blocks.peek().is_none()));
        let len = block.len() as u16;
        out.extend(len.to_le_bytes());
        out.extend((!len).to_le_bytes());
        out.extend_from_slice(block);
    }
    let (mut a, mut b) = (1u32, 0u32);
    for part in data.chunks(5552) {
        for &byte in part {
            a += u32::from(byte);
            b += a;
        }
        a %= 65521;
        b %= 65521;
    }
    out.extend((b << 16 | a).to_be_bytes());
    out
}
