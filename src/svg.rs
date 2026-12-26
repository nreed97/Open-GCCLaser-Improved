//! Reads an SVG design and picks out the outlines to cut.
//!
//! An outline is a cut when it is at most `cut_width` millimetres wide, or is one of Inkscape's
//! hairlines. Wider outlines and fills would be engraved, which isn't built yet: they are left out and
//! reported. Anything that would make a cut come out differently from the design is refused.

use usvg::tiny_skia_path::{PathSegment, Point};
use usvg::{Group, Node, Paint, Transform, Tree, roxmltree};

use crate::pens;

/// SVG's CSS pixels: 96 to the inch.
const MM_PER_PX: f64 = 25.4 / 96.0;
/// The stroke width given to Inkscape hairlines, in the file's own units.
const HAIRLINE: &str = "0.000001";

#[derive(Debug, Clone, PartialEq)]
pub struct Cut {
    pub pen: u8,
    /// Millimetres from the page's top-left corner, Y down. A closed shape ends where it starts.
    pub points: Vec<(f64, f64)>,
    pub closed: bool,
}

#[derive(Debug, Clone, PartialEq, Default)]
pub struct Design {
    pub width_mm: f64,
    pub height_mm: f64,
    /// In drawing order.
    pub cuts: Vec<Cut>,
    /// Things in the file that are not in `cuts`, or that the user should check.
    pub notes: Vec<String>,
}

#[derive(Default)]
struct LeftOut {
    fills: usize,
    wide: usize,
    narrowest_wide: f64,
}

struct Reader {
    cut_width: f64,
    /// Flattening tolerance in mm.
    tolerance: f64,
    cuts: Vec<Cut>,
    left_out: LeftOut,
}

/// `cut_width` and `tolerance` (how far a straight segment may stray from a curve) are in mm.
pub fn read(data: &[u8], cut_width: f64, tolerance: f64) -> Result<Design, String> {
    let text = std::str::from_utf8(data).map_err(|_| "not a UTF-8 SVG file".to_string())?;
    let xml_options = roxmltree::ParsingOptions {
        allow_dtd: true,
        ..Default::default()
    };
    let xml = roxmltree::Document::parse_with_options(text, xml_options)
        .map_err(|e| format!("not an SVG file: {e}"))?;
    let mut notes = Vec::new();

    let root = xml.root_element();
    let physical = |name| {
        root.attribute(name).is_some_and(|v: &str| {
            ["mm", "cm", "in", "pt", "pc"]
                .iter()
                .any(|unit| v.trim().ends_with(unit))
        })
    };
    if !(physical("width") && physical("height")) {
        notes.push(
            "the file doesn't give its size in mm or inches; read as 96 pixels per inch, so check the size"
                .to_string(),
        );
    }
    let count = |names: &[&str]| {
        xml.descendants()
            .filter(|n| n.is_element() && names.contains(&n.tag_name().name()))
            .count()
    };
    let texts = count(&["text", "flowRoot"]);
    if texts > 0 {
        notes.push(format!(
            "{texts} text object(s) left out: convert text to paths first (Inkscape: Path > Object to Path)"
        ));
    }
    let images = count(&["image"]);
    if images > 0 {
        notes.push(format!(
            "{images} image(s) left out: engraving isn't built yet"
        ));
    }

    let source = widen_hairlines(text, &xml);
    // A design must not make the program read other files.
    let mut resolvers = usvg::Resolvers::default();
    resolvers.image_href.resolve_string = Box::new(|_, _, _| None);
    let tree = Tree::from_str(&source, &usvg::Options::default(), &resolvers)
        .map_err(|e| format!("could not read the SVG: {e}"))?;

    let mut reader = Reader {
        cut_width,
        tolerance,
        cuts: Vec::new(),
        left_out: LeftOut {
            narrowest_wide: f64::INFINITY,
            ..LeftOut::default()
        },
    };
    reader.group(tree.root(), false)?;

    let left = reader.left_out;
    if left.wide > 0 {
        notes.push(format!(
            "{} outline(s) wider than {cut_width} mm left out (narrowest is {:.3} mm): engraving isn't built \
             yet; make them thinner or raise --cut-width to cut them",
            left.wide, left.narrowest_wide
        ));
    }
    if left.fills > 0 {
        notes.push(format!(
            "{} fill(s) not engraved: engraving isn't built yet",
            left.fills
        ));
    }
    Ok(Design {
        width_mm: f64::from(tree.size().width()) * MM_PER_PX,
        height_mm: f64::from(tree.size().height()) * MM_PER_PX,
        cuts: reader.cuts,
        notes,
    })
}

/// Inkscape draws a hairline as `-inkscape-stroke:hairline` next to an ordinary stroke width, which
/// other programs use instead. Give those a width of next to nothing so they count as cuts.
fn widen_hairlines(text: &str, xml: &roxmltree::Document) -> String {
    let mut edits: Vec<(std::ops::Range<usize>, String)> = xml
        .descendants()
        .flat_map(|n| n.attributes())
        .filter(|a| a.name() == "style")
        .filter_map(|a| {
            let is_hairline = |d: &str| {
                d.split_once(':')
                    .is_some_and(|(k, v)| k.trim() == "-inkscape-stroke" && v.trim() == "hairline")
            };
            if !a.value().split(';').any(is_hairline) {
                return None;
            }
            let mut style: String = a
                .value()
                .split(';')
                .filter(|d| {
                    d.split_once(':')
                        .is_some_and(|(k, _)| k.trim() != "stroke-width")
                })
                .map(|d| format!("{d};"))
                .collect();
            style.push_str(&format!("stroke-width:{HAIRLINE}"));
            let style = style
                .replace('&', "&amp;")
                .replace('<', "&lt;")
                .replace('"', "&quot;")
                .replace('\'', "&apos;");
            Some((a.range_value(), style))
        })
        .collect();
    edits.sort_by_key(|e| e.0.start);
    let mut out = text.to_string();
    for (range, value) in edits.into_iter().rev() {
        out.replace_range(range, &value);
    }
    out
}

impl Reader {
    fn group(&mut self, group: &Group, clipped: bool) -> Result<(), String> {
        if group.opacity().get() == 0.0 {
            return Ok(());
        }
        let clipped = clipped || group.clip_path().is_some() || group.mask().is_some();
        for node in group.children() {
            match node {
                Node::Group(g) => self.group(g, clipped)?,
                Node::Path(p) => self.path(p, clipped)?,
                // Both are noted from the XML.
                Node::Image(_) | Node::Text(_) => {}
            }
        }
        Ok(())
    }

    fn path(&mut self, path: &usvg::Path, clipped: bool) -> Result<(), String> {
        if !path.is_visible() {
            return Ok(());
        }
        let white = |paint: &Paint| matches!(paint, Paint::Color(c) if (c.red, c.green, c.blue) == (255, 255, 255));
        if path
            .fill()
            .is_some_and(|f| f.opacity().get() > 0.0 && !white(f.paint()))
        {
            self.left_out.fills += 1;
        }
        let Some(stroke) = path.stroke() else {
            return Ok(());
        };
        // White outlines burn nothing, as with GL358.
        if stroke.opacity().get() == 0.0 || white(stroke.paint()) {
            return Ok(());
        }
        let ts = path.abs_transform();
        let scale = f64::from((ts.sx * ts.sy - ts.kx * ts.ky).abs()).sqrt();
        let width = f64::from(stroke.width().get()) * scale * MM_PER_PX;
        // A little slack, so a width typed as exactly the limit survives the unit conversions.
        if width > self.cut_width + 1e-5 {
            self.left_out.wide += 1;
            self.left_out.narrowest_wide = self.left_out.narrowest_wide.min(width);
            return Ok(());
        }
        let Paint::Color(c) = stroke.paint() else {
            return Err(
                "an outline to be cut has a gradient or pattern; give it a plain colour".into(),
            );
        };
        if stroke.dasharray().is_some() {
            return Err("dashed outlines can't be cut yet; make the line solid".into());
        }
        if clipped {
            return Err(
                "an outline to be cut is inside a clip or mask; apply or remove the clip first"
                    .into(),
            );
        }
        self.flatten(path.data(), ts, pens::nearest(c.red, c.green, c.blue))
    }

    /// Turn one path into straight-line cuts, one per subpath.
    fn flatten(
        &mut self,
        data: &usvg::tiny_skia_path::Path,
        ts: Transform,
        pen: u8,
    ) -> Result<(), String> {
        let at = |p: Point| {
            let (x, y) = (f64::from(p.x), f64::from(p.y));
            let px = f64::from(ts.sx) * x + f64::from(ts.kx) * y + f64::from(ts.tx);
            let py = f64::from(ts.ky) * x + f64::from(ts.sy) * y + f64::from(ts.ty);
            (px * MM_PER_PX, py * MM_PER_PX)
        };
        let mut points: Vec<(f64, f64)> = Vec::new();
        for segment in data.segments() {
            let last = points.last().copied().unwrap_or_default();
            match segment {
                PathSegment::MoveTo(p) => {
                    self.push(pen, std::mem::take(&mut points), false)?;
                    points.push(at(p));
                }
                PathSegment::LineTo(p) => points.push(at(p)),
                PathSegment::QuadTo(c, p) => {
                    let (c, p) = (at(c), at(p));
                    // The same curve as a cubic.
                    let toward = |a: (f64, f64)| {
                        (a.0 + (c.0 - a.0) * 2.0 / 3.0, a.1 + (c.1 - a.1) * 2.0 / 3.0)
                    };
                    cubic(
                        &mut points,
                        [last, toward(last), toward(p), p],
                        self.tolerance,
                        0,
                    );
                }
                PathSegment::CubicTo(a, b, p) => {
                    cubic(&mut points, [last, at(a), at(b), at(p)], self.tolerance, 0);
                }
                PathSegment::Close => {
                    if let Some(&first) = points.first() {
                        points.push(first);
                        self.push(pen, std::mem::take(&mut points), true)?;
                        // Anything drawn after closing starts from the same place.
                        points.push(first);
                    }
                }
            }
        }
        self.push(pen, points, false)
    }

    fn push(&mut self, pen: u8, points: Vec<(f64, f64)>, closed: bool) -> Result<(), String> {
        if points.iter().any(|p| !(p.0.is_finite() && p.1.is_finite())) {
            return Err("the design has a coordinate that isn't a number".into());
        }
        if points.len() > 1 {
            // A path that ends where it began is closed, whether or not it says so.
            let closed = closed || (points.len() > 2 && points.first() == points.last());
            self.cuts.push(Cut {
                pen,
                points,
                closed,
            });
        }
        Ok(())
    }
}

/// Add the points of a cubic Bezier after its first one, halving until it is nearly straight.
fn cubic(out: &mut Vec<(f64, f64)>, c: [(f64, f64); 4], tolerance: f64, depth: u32) {
    // How far the control points are from where a straight line would have them; the curve strays
    // from its chord by at most three quarters of this.
    let off = |i: usize, t: f64| {
        let x = c[0].0 + (c[3].0 - c[0].0) * t - c[i].0;
        let y = c[0].1 + (c[3].1 - c[0].1) * t - c[i].1;
        x.hypot(y)
    };
    if depth >= 16 || off(1, 1.0 / 3.0).max(off(2, 2.0 / 3.0)) * 0.75 <= tolerance {
        out.push(c[3]);
        return;
    }
    let mid = |a: (f64, f64), b: (f64, f64)| ((a.0 + b.0) / 2.0, (a.1 + b.1) / 2.0);
    let (ab, bc, cd) = (mid(c[0], c[1]), mid(c[1], c[2]), mid(c[2], c[3]));
    let (abc, bcd) = (mid(ab, bc), mid(bc, cd));
    let m = mid(abc, bcd);
    cubic(out, [c[0], ab, abc, m], tolerance, depth + 1);
    cubic(out, [m, bcd, cd, c[3]], tolerance, depth + 1);
}
