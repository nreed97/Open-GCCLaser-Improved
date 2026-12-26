//! Reads a job file back. Ported from Open-GCCLaser's `tools/gccview/gccview.py`.
//!
//! Job files are data from outside, so every malformed input is an error, never a crash.

use std::fmt;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Token {
    Name(String),
    /// An escape command without its ESC.
    Esc(String),
    Hpgl(String, Vec<String>),
    /// The packed payload of one `ESC*b<n>W`.
    Row(Vec<u8>),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DecodeError(pub String);

impl fmt::Display for DecodeError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for DecodeError {}

fn error<T>(message: impl Into<String>) -> Result<T, DecodeError> {
    Err(DecodeError(message.into()))
}

/// Length of the digits at the start of `d`.
fn digits(d: &[u8]) -> usize {
    d.iter().take_while(|c| c.is_ascii_digit()).count()
}

/// Length of an escape command after its ESC, for every form except the name and rows.
fn escape_len(d: &[u8]) -> Option<usize> {
    for fixed in [&b"IN;"[..], b"%A;", b"%D;", b"%E;"] {
        if d.starts_with(fixed) {
            return Some(fixed.len());
        }
    }
    // [%*&!] [letter] [-]digits letter [;]
    if !matches!(d.first(), Some(b'%' | b'*' | b'&' | b'!')) {
        return None;
    }
    let mut i = 1;
    if d.get(i).is_some_and(u8::is_ascii_alphabetic) {
        i += 1;
    }
    if d.get(i) == Some(&b'-') {
        i += 1;
    }
    i += digits(&d[i..]);
    if !d.get(i).is_some_and(u8::is_ascii_alphabetic) {
        return None;
    }
    i += 1;
    if d.get(i) == Some(&b';') {
        i += 1;
    }
    Some(i)
}

pub fn parse(data: &[u8]) -> Result<Vec<Token>, DecodeError> {
    const ESC: u8 = 0x1b;
    let latin1 = |b: &[u8]| b.iter().map(|&c| char::from(c)).collect::<String>();
    let mut tokens = Vec::new();
    let mut i = 0;
    while i < data.len() {
        let rest = &data[i..];
        if rest[0] == ESC {
            let body = &rest[1..];
            if let Some(name) = body.strip_prefix(b"%N") {
                let Some(end) = name.iter().position(|&c| c == ESC) else {
                    return error("the job name is not finished");
                };
                tokens.push(Token::Name(latin1(&name[..end])));
                i += 3 + end;
                continue;
            }
            if let Some(after) = body.strip_prefix(b"*b") {
                let n = digits(after);
                if n > 0 && after.get(n) == Some(&b'W') {
                    let start = i + 3 + n + 1;
                    let payload = std::str::from_utf8(&after[..n])
                        .ok()
                        .and_then(|s| s.parse::<usize>().ok())
                        .and_then(|len| start.checked_add(len))
                        .and_then(|end| data.get(start..end));
                    let Some(payload) = payload else {
                        return error(format!("the row at byte {i} is cut short"));
                    };
                    tokens.push(Token::Row(payload.to_vec()));
                    i = start + payload.len();
                    continue;
                }
            }
            let Some(len) = escape_len(body) else {
                return error(format!("unknown escape command at byte {i}"));
            };
            tokens.push(Token::Esc(latin1(&body[..len])));
            i += 1 + len;
            continue;
        }
        let is_command = rest.len() >= 2 && rest[..2].iter().all(u8::is_ascii_uppercase);
        let end = rest.iter().position(|&c| c == b';' || c == ESC);
        match end {
            Some(end) if is_command && end >= 2 && rest[end] == b';' => {
                let args = latin1(&rest[2..end])
                    .split(',')
                    .filter(|a| !a.is_empty())
                    .map(str::to_string)
                    .collect();
                tokens.push(Token::Hpgl(latin1(&rest[..2]), args));
                i += end + 1;
            }
            _ => return error(format!("unreadable bytes at {i}")),
        }
    }
    Ok(tokens)
}

pub fn unpack_row(payload: &[u8]) -> Result<Vec<u8>, DecodeError> {
    let [hi, lo, runs @ ..] = payload else {
        return error("a row is shorter than its header");
    };
    let len = usize::from(u16::from_be_bytes([*hi, *lo]));
    let mut out = Vec::with_capacity(len);
    for &[count, value] in runs.as_chunks::<2>().0 {
        if count == 0 {
            break;
        }
        out.resize(out.len() + usize::from(count), value);
        if out.len() > len {
            break;
        }
    }
    if out.len() != len {
        return error(format!(
            "a row unpacks to {} bytes, its header says {len}",
            out.len()
        ));
    }
    Ok(out)
}

/// A raster row as sent: `data` is in travel order and starts at `x`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SentRow {
    pub x: i32,
    pub y: i32,
    pub reverse: bool,
    pub levels: bool,
    pub pen: u8,
    pub data: Vec<u8>,
}

impl SentRow {
    pub fn dots(&self) -> usize {
        self.data.len() * if self.levels { 1 } else { 8 }
    }

    /// The burned dots as (x, level 1..=255).
    pub fn burned(&self) -> impl Iterator<Item = (i64, u8)> + '_ {
        (0..self.dots()).filter_map(move |i| {
            let level = if self.levels {
                self.data[i]
            } else if self.data[i / 8] & (0x80 >> (i % 8)) != 0 {
                255
            } else {
                0
            };
            let x = i64::from(self.x);
            let x = if self.reverse {
                x - 1 - i as i64
            } else {
                x + i as i64
            };
            (level != 0).then_some((x, level))
        })
    }
}

/// What a job file does, with head positions as the stream alone implies them.
#[derive(Debug, Clone, Default)]
pub struct Stream {
    pub name: String,
    /// (speed in 0.1 %, power %) in pen order.
    pub pens: Vec<(u32, u32)>,
    pub ramp_mask: Option<u32>,
    pub dpi: u32,
    pub ppi: Option<u32>,
    pub freqs: Option<(i64, i64, i64)>,
    pub scale_y: Option<u32>,
    /// The start was given with `PA`.
    pub absolute: bool,
    pub rows: Vec<SentRow>,
    /// (pen, points)
    pub paths: Vec<(u8, Vec<(i32, i32)>)>,
}

/// Far beyond any machine, and small enough that sums of two cannot overflow.
const COORD_MAX: i32 = 10_000_000;

fn number(s: &str) -> Result<i32, DecodeError> {
    match s.parse::<i32>() {
        Ok(v) if (-COORD_MAX..=COORD_MAX).contains(&v) => Ok(v),
        _ => error(format!("bad number {s:?}")),
    }
}

pub fn interpret(data: &[u8]) -> Result<Stream, DecodeError> {
    let mut job = Stream::default();
    let (mut x, mut y) = (0i32, 0i32);
    let mut pen = 1u8;
    let mut pen_down = false;
    let mut pending_row: Option<Vec<u8>> = None;
    let (mut in_raster, mut levels) = (false, false);
    let mut speed = None;
    let (mut fr, mut fv, mut ff) = (None, None, None);
    for token in parse(data)? {
        match token {
            Token::Name(name) => job.name = name,
            Token::Esc(s) => {
                let s = s.strip_suffix(';').unwrap_or(&s);
                if s == "%A" || s == "%D" {
                    (in_raster, levels) = (true, s == "%D");
                } else if s == "%E" {
                    in_raster = false;
                } else if let Some(v) = s.strip_prefix("*t").and_then(|s| s.strip_suffix('R')) {
                    job.dpi = v.parse().unwrap_or(0);
                } else if let Some(v) = s.strip_prefix("*U").and_then(|s| s.strip_suffix('R')) {
                    fr = v.parse().ok();
                } else if let Some(v) = s.strip_prefix("*U").and_then(|s| s.strip_suffix('V')) {
                    fv = v.parse().ok();
                } else if let Some(v) = s.strip_prefix("*M").and_then(|s| s.strip_suffix('F')) {
                    ff = v.parse().ok();
                }
                if let (Some(r), Some(v), Some(f)) = (fr, fv, ff) {
                    job.freqs = Some((r, v, f));
                }
            }
            Token::Row(payload) => pending_row = Some(unpack_row(&payload)?),
            Token::Hpgl(cmd, args) => match cmd.as_str() {
                "VS" | "FS" => {
                    let v = args.first().map_or(Ok(-1), |a| number(a))?;
                    let Ok(v) = u32::try_from(v) else {
                        return error(format!("bad {cmd} value"));
                    };
                    if cmd == "VS" {
                        speed = Some(v);
                    } else if let Some(speed) = speed.take() {
                        job.pens.push((speed, v));
                    } else {
                        return error("FS without VS");
                    }
                }
                "RS" => job.ramp_mask = args.first().and_then(|a| a.parse().ok()),
                "PI" => job.ppi = args.first().and_then(|a| a.parse().ok()),
                "SC" if args.len() == 4 => {
                    let x_scale = number(&args[1])?;
                    let y_scale = number(&args[3])?;
                    if job.dpi == 0 {
                        job.dpi = u32::try_from(x_scale).unwrap_or(0);
                    }
                    if y_scale != x_scale {
                        job.scale_y = u32::try_from(y_scale).ok();
                    }
                }
                "SP" => {
                    let v = args.first().map_or(Ok(0), |a| number(a))?;
                    pen = u8::try_from(v).map_err(|_| DecodeError(format!("bad pen {v}")))?;
                    pen_down = false;
                }
                "PA" if args.len() >= 2 => {
                    (x, y) = (number(&args[0])?, number(&args[1])?);
                    job.absolute = true;
                }
                "PR" | "PU" | "PD" => {
                    for pair in args.as_chunks::<2>().0 {
                        let (dx, dy) = (number(&pair[0])?, number(&pair[1])?);
                        if in_raster
                            && dy == 0
                            && dx != 0
                            && let Some(data) = pending_row.take()
                        {
                            let reverse = dx < 0;
                            job.rows.push(SentRow {
                                x,
                                y,
                                reverse,
                                levels,
                                pen,
                                data,
                            });
                        }
                        let (nx, ny) = (x + dx, y + dy);
                        if nx.abs() > COORD_MAX || ny.abs() > COORD_MAX {
                            return error("the head runs far off any bed");
                        }
                        if cmd == "PD" {
                            if !pen_down {
                                job.paths.push((pen, vec![(x, y)]));
                                pen_down = true;
                            }
                            if let Some((_, points)) = job.paths.last_mut() {
                                points.push((nx, ny));
                            }
                        } else {
                            pen_down = false;
                        }
                        (x, y) = (nx, ny);
                    }
                    if cmd == "PU" {
                        pen_down = false;
                    }
                }
                _ => {}
            },
        }
    }
    Ok(job)
}
