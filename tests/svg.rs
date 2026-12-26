//! From an SVG design to a job. Nothing here talks to the laser.

use open_gcclaser::cutjob::{self, Settings, Start};
use open_gcclaser::encoder::{Pen, Position};
use open_gcclaser::{capture, encode, svg};

const TOLERANCE: f64 = 0.25 * 25.4 / 500.0;

/// A 200 x 100 mm page with one unit to the millimetre.
fn page(body: &str) -> String {
    format!(
        r#"<svg xmlns="http://www.w3.org/2000/svg" xmlns:xlink="http://www.w3.org/1999/xlink"
            width="200mm" height="100mm" viewBox="0 0 200 100">{body}</svg>"#
    )
}

fn read(body: &str) -> svg::Design {
    svg::read(page(body).as_bytes(), 0.1, TOLERANCE).expect("readable")
}

fn refused(body: &str) -> String {
    let design = svg::read(page(body).as_bytes(), 0.1, TOLERANCE);
    match design.and_then(|d| cutjob::build(&d, &Settings::default())) {
        Err(message) => message,
        Ok(_) => panic!("not refused: {body}"),
    }
}

fn close(a: (f64, f64), b: (f64, f64)) -> bool {
    (a.0 - b.0).abs() < 0.001 && (a.1 - b.1).abs() < 0.001
}

const RED: &str = r##"fill="none" stroke="#ff0000" stroke-width="0.05""##;

/// The cut-only GL358 captures, drawn again as SVG, come out byte for byte.
#[test]
fn an_svg_of_a_cut_capture_gives_the_same_job() {
    for n in [3, 4, 5] {
        let file = format!("tests/golden/1.5x1.5CuttingTest-{n}.prn");
        let data = std::fs::read(&file).unwrap();
        let wanted = capture::job_from_capture(&data).unwrap();
        assert!(wanted.rows.is_empty(), "{file}");

        // GL358 made these relative to the head, with negative coordinates. Draw them shifted onto
        // the page and shift the job back. Where a design lands is checked separately.
        assert_eq!(wanted.position, Position::Relative, "{file}");
        // One SVG unit is one dot.
        const SHIFT: i32 = 1000;
        let mut body = String::new();
        for path in &wanted.paths {
            let (r, g, b) = open_gcclaser::pens::DEFAULT_COLORS[usize::from(path.pen) - 1];
            let points: Vec<String> = path
                .points
                .iter()
                .map(|&(x, y)| format!("{},{}", x + SHIFT, y + SHIFT))
                .collect();
            body += &format!(
                r#"<polyline fill="none" stroke="rgb({r},{g},{b})" stroke-width="0.5" points="{}"/>"#,
                points.join(" ")
            );
        }
        let dpi = wanted.dpi;
        let text = format!(
            r#"<svg xmlns="http://www.w3.org/2000/svg" width="10in" height="10in"
                viewBox="0 0 {0} {0}">{body}</svg>"#,
            10 * dpi
        );
        let design = svg::read(text.as_bytes(), 0.1, TOLERANCE).unwrap();
        let settings = Settings {
            name: wanted.name.clone(),
            pens: wanted.pens,
            ppi: wanted.ppi,
            dpi: wanted.dpi,
            start: Start::Relative,
        };
        let mut built = cutjob::build(&design, &settings).unwrap();
        for point in built.job.paths.iter_mut().flat_map(|p| &mut p.points) {
            *point = (point.0 - SHIFT, point.1 - SHIFT);
        }
        assert_eq!(encode(&built.job).unwrap().bytes, data, "{file}");
    }
}

#[test]
fn units_and_transforms_give_millimetres() {
    let design = read(&format!(
        r#"<g transform="translate(10,20) scale(2)"><line x1="0" y1="0" x2="5" y2="0" {RED}/></g>"#
    ));
    assert!((design.width_mm - 200.0).abs() < 0.001);
    assert!(close(design.cuts[0].points[0], (10.0, 20.0)));
    assert!(close(design.cuts[0].points[1], (20.0, 20.0)));
    assert!(design.notes.is_empty(), "{:?}", design.notes);
}

#[test]
fn shapes_close_and_curves_stay_close_to_the_true_curve() {
    let design = read(&format!(
        r#"<circle cx="50" cy="50" r="40" {RED}/><rect x="1" y="1" width="5" height="5" {RED}/>"#
    ));
    assert_eq!(design.cuts.len(), 2);
    assert!(design.cuts.iter().all(|c| c.closed));
    let circle = &design.cuts[0].points;
    assert_eq!(circle.first(), circle.last());
    for pair in circle.windows(2) {
        // Both ends and the middle of every segment are within 0.03 mm of the radius.
        let middle = ((pair[0].0 + pair[1].0) / 2.0, (pair[0].1 + pair[1].1) / 2.0);
        for p in [pair[0], middle, pair[1]] {
            let off = (p.0 - 50.0).hypot(p.1 - 50.0) - 40.0;
            assert!(off.abs() < 0.03, "{off}");
        }
    }
}

#[test]
fn only_thin_outlines_are_cut_and_the_rest_is_reported() {
    let design = read(
        r##"<line x1="1" y1="1" x2="9" y2="1" stroke="#000" stroke-width="0.1"/>
        <line x1="1" y1="2" x2="9" y2="2" stroke="#000" stroke-width="0.2"/>
        <line x1="1" y1="3" x2="9" y2="3" stroke="#fff" stroke-width="0.01"/>
        <rect x="1" y="4" width="9" height="9" fill="#000"/>
        <g display="none"><line x1="1" y1="5" x2="9" y2="5" stroke="#000" stroke-width="0.01"/></g>
        <text x="1" y="20">hello</text>"##,
    );
    assert_eq!(design.cuts.len(), 1);
    let notes = design.notes.join("\n");
    for word in ["text", "wider than 0.1 mm", "fill(s)"] {
        assert!(notes.contains(word), "{word}: {notes}");
    }
}

#[test]
fn inkscape_hairlines_are_cuts_whatever_width_they_carry() {
    let design = read(
        r##"<path d="M 1,1 H 9" style="fill:none;stroke:#ff0000;stroke-width:0.264583;-inkscape-stroke:hairline"/>
        <path d="M 1,2 H 9" style="stroke:#ff0000;-inkscape-stroke:hairline;stroke-width:3"/>
        <g style="stroke:#0000ff;stroke-width:1;-inkscape-stroke:hairline"><path d="M 1,3 H 9"/></g>"##,
    );
    let pens: Vec<u8> = design.cuts.iter().map(|c| c.pen).collect();
    assert_eq!(pens, [2, 2, 5]);
}

#[test]
fn what_would_cut_wrongly_is_refused() {
    let line = r#"<line x1="1" y1="1" x2="50" y2="1""#;
    assert!(refused(&format!(r#"{line} {RED} stroke-dasharray="2 2"/>"#)).contains("dashed"));
    assert!(
        refused(&format!(
            r#"<clipPath id="c"><rect width="10" height="10"/></clipPath>
            <g clip-path="url(#c)">{line} {RED}/></g>"#
        ))
        .contains("clip")
    );
    assert!(
        refused(
            r##"<linearGradient id="g"><stop offset="0" stop-color="red"/>
            <stop offset="1" stop-color="blue"/></linearGradient>
            <rect x="1" y="1" width="50" height="5" fill="none" stroke="url(#g)" stroke-width="0.05"/>"##
        )
        .contains("gradient")
    );
    assert!(refused(&format!(r#"<line x1="-5" y1="1" x2="50" y2="1" {RED}/>"#)).contains("edge"));
    assert!(refused("").contains("nothing to cut"));
}

#[test]
fn a_shape_off_the_page_is_left_out() {
    let design = read(&format!(
        r#"<line x1="1" y1="1" x2="9" y2="1" {RED}/><line x1="300" y1="1" x2="309" y2="1" {RED}/>"#
    ));
    let built = cutjob::build(&design, &Settings::default()).unwrap();
    assert_eq!(built.job.paths.len(), 1);
    assert!(built.notes[0].contains("outside the page"));
}

#[test]
fn a_page_bigger_than_the_bed_is_refused_where_it_reaches_past_it() {
    let text = format!(
        r#"<svg xmlns="http://www.w3.org/2000/svg" width="900mm" height="100mm"
            viewBox="0 0 900 100"><line x1="1" y1="1" x2="700" y2="1" {RED}/></svg>"#
    );
    let design = svg::read(text.as_bytes(), 0.1, TOLERANCE).unwrap();
    let job = cutjob::build(&design, &Settings::default()).unwrap().job;
    assert!(
        encode(&job)
            .unwrap_err()
            .to_string()
            .contains("leaves the bed")
    );
}

#[test]
fn pens_go_by_colour_in_pen_order_and_power_0_is_left_out() {
    let design = read(
        r##"<line x1="1" y1="1" x2="9" y2="1" stroke="#0000fe" stroke-width="0.05"/>
        <line x1="1" y1="2" x2="9" y2="2" stroke="#fe0000" stroke-width="0.05"/>
        <line x1="1" y1="3" x2="9" y2="3" stroke="#000000" stroke-width="0.05"/>"##,
    );
    let mut settings = Settings::default();
    settings.pens[0] = Pen {
        power: 0,
        ..Pen::default()
    };
    let built = cutjob::build(&design, &settings).unwrap();
    let pens: Vec<u8> = built.job.paths.iter().map(|p| p.pen).collect();
    assert_eq!(pens, [1, 2, 5]);
    assert_eq!(encode(&built.job).unwrap().left_out, [1]);
}

#[test]
fn a_file_without_real_units_says_so() {
    let text = format!(
        r#"<svg xmlns="http://www.w3.org/2000/svg" width="96" height="96">
        <line x1="0" y1="1" x2="96" y2="1" {RED}/></svg>"#
    );
    let design = svg::read(text.as_bytes(), 0.1, TOLERANCE).unwrap();
    assert!((design.width_mm - 25.4).abs() < 0.001);
    assert!(design.notes[0].contains("96 pixels"));
}

#[test]
fn a_home_job_has_the_page_corner_at_the_home_corner() {
    let design = read(&format!(
        r#"<line x1="0" y1="0" x2="25.4" y2="25.4" {RED}/>"#
    ));
    let job = cutjob::build(&design, &Settings::default()).unwrap().job;
    // 500 dots to the inch, and Home jobs add 491 dots to X.
    assert_eq!(job.paths[0].points, [(491, 0), (991, 500)]);
}
