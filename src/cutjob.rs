//! Places a design's cuts on the machine and makes a [`Job`] of them.

use crate::encoder::{Job, PENS, Path, Pen, Position, default_park};
use crate::limits;
use crate::svg::Design;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Start {
    /// The page's top-left corner is the machine's home corner; the head parks afterwards.
    #[default]
    Home,
    /// As `Home`, without the park move.
    HomeNoPark,
    /// The page's top-left corner is wherever the head is.
    Relative,
}

#[derive(Debug, Clone)]
pub struct Settings {
    pub name: String,
    pub pens: [Pen; PENS],
    pub ppi: Option<u32>,
    pub dpi: u32,
    pub start: Start,
}

impl Default for Settings {
    fn default() -> Self {
        Settings {
            name: "Untitled".into(),
            pens: [Pen::default(); PENS],
            ppi: None,
            dpi: 500,
            start: Start::Home,
        }
    }
}

#[derive(Debug, Clone)]
pub struct Built {
    pub job: Job,
    pub notes: Vec<String>,
}

/// Cuts go out pen by pen, and in drawing order within a pen (GL358's "Normal" order).
pub fn build(design: &Design, settings: &Settings) -> Result<Built, String> {
    let dpi = settings.dpi;
    if !(200..=1000).contains(&dpi) {
        return Err(limits::LimitError::Dpi(dpi).to_string());
    }
    let per_mm = f64::from(dpi) / 25.4;
    let home_x = match settings.start {
        Start::Relative => 0,
        _ => limits::home_offset_x(dpi),
    };
    let mut notes = Vec::new();
    let mut paths = Vec::new();
    let mut off_page = 0;
    for cut in &design.cuts {
        // One dot of slack for lines drawn exactly on the page edge.
        let slack = 1.0 / per_mm;
        let on_x = |x: f64| x >= -slack && x <= design.width_mm + slack;
        let on_y = |y: f64| y >= -slack && y <= design.height_mm + slack;
        let low = cut
            .points
            .iter()
            .fold((f64::MAX, f64::MAX), |a, p| (a.0.min(p.0), a.1.min(p.1)));
        let high = cut
            .points
            .iter()
            .fold((f64::MIN, f64::MIN), |a, p| (a.0.max(p.0), a.1.max(p.1)));
        if high.0 < -slack
            || high.1 < -slack
            || low.0 > design.width_mm + slack
            || low.1 > design.height_mm + slack
        {
            off_page += 1;
            continue;
        }
        if !(on_x(low.0) && on_x(high.0) && on_y(low.1) && on_y(high.1)) {
            return Err(format!(
                "an outline crosses the edge of the page (it runs from {:.1}, {:.1} to {:.1}, {:.1} mm on a \
                 {:.1} x {:.1} mm page); move it onto the page",
                low.0, low.1, high.0, high.1, design.width_mm, design.height_mm
            ));
        }
        let mut points: Vec<(i32, i32)> = cut
            .points
            .iter()
            .map(|&(x, y)| {
                // Nearest dot. The page check above keeps these small, except on an absurd page.
                let dot = |mm: f64| (mm * per_mm + 0.5).floor() as i64;
                (dot(x).saturating_add(home_x), dot(y))
            })
            .map(|(x, y)| {
                let clamp = |v: i64| v.clamp(i32::MIN.into(), i32::MAX.into()) as i32;
                (clamp(x), clamp(y))
            })
            .collect();
        points.dedup();
        if points.len() > 1 {
            paths.push(Path {
                pen: cut.pen,
                points,
            });
        }
    }
    if off_page > 0 {
        notes.push(format!("{off_page} outline(s) outside the page left out"));
    }
    paths.sort_by_key(|p| p.pen);
    if paths.is_empty() {
        return Err("there is nothing to cut in this design".into());
    }
    let park = default_park(dpi);
    let job = Job {
        name: settings.name.clone(),
        pens: settings.pens,
        ppi: settings.ppi,
        dpi,
        position: match settings.start {
            Start::Home => Position::Home { park },
            Start::HomeNoPark => Position::HomeNoPark,
            Start::Relative => Position::Relative,
        },
        paths,
        ..Job::default()
    };
    Ok(Built { job, notes })
}
