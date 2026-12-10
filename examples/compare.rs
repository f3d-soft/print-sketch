//! Compares the plugin's curves (from `sketch.inspect`) with SolidCraft's own `sketch.export_svg`
//! of the same sketch: the furthest any point of one lies from the other, in mm.
//! cargo run --example compare -- inspect.json export_svg.json
use sketch_print::svg::{Drawing, Op};

fn samples(d: &Drawing) -> Vec<(f64, f64)> {
    let mut out = Vec::new();
    for p in &d.paths {
        let mut at = (0.0, 0.0);
        let mut start = at;
        for op in p {
            match *op {
                Op::M(x, y) => {
                    at = (x, y);
                    start = at;
                    out.push(at);
                }
                Op::L(x, y) => {
                    let n = (((x - at.0).hypot(y - at.1)) / 0.25).ceil().max(1.0) as usize;
                    for i in 1..=n {
                        let t = i as f64 / n as f64;
                        out.push((at.0 + (x - at.0) * t, at.1 + (y - at.1) * t));
                    }
                    at = (x, y);
                }
                Op::C(a, b, c, d, x, y) => {
                    for i in 1..=200 {
                        let t = i as f64 / 200.0;
                        let u = 1.0 - t;
                        let (c0, c1, c2, c3) = (u * u * u, 3.0 * u * u * t, 3.0 * u * t * t, t * t * t);
                        out.push((at.0 * c0 + a * c1 + c * c2 + x * c3, at.1 * c0 + b * c1 + d * c2 + y * c3));
                    }
                    at = (x, y);
                }
                Op::Z => {
                    let n = (((start.0 - at.0).hypot(start.1 - at.1)) / 0.25).ceil().max(1.0) as usize;
                    for i in 1..=n {
                        let t = i as f64 / n as f64;
                        out.push((at.0 + (start.0 - at.0) * t, at.1 + (start.1 - at.1) * t));
                    }
                    at = start;
                }
            }
        }
    }
    out
}

fn seg_dist(p: (f64, f64), a: (f64, f64), b: (f64, f64)) -> f64 {
    let (dx, dy) = (b.0 - a.0, b.1 - a.1);
    let l2 = dx * dx + dy * dy;
    let t = if l2 > 0.0 { (((p.0 - a.0) * dx + (p.1 - a.1) * dy) / l2).clamp(0.0, 1.0) } else { 0.0 };
    (p.0 - a.0 - t * dx).hypot(p.1 - a.1 - t * dy)
}

/// The furthest any sample of `a` lies from the polyline of `b` (its consecutive samples; a jump
/// of more than 1 mm is a new path, not a segment).
fn furthest(a: &[(f64, f64)], b: &[(f64, f64)]) -> (f64, (f64, f64)) {
    let segs: Vec<((f64, f64), (f64, f64))> =
        b.windows(2).filter(|w| (w[0].0 - w[1].0).hypot(w[0].1 - w[1].1) < 1.0).map(|w| (w[0], w[1])).collect();
    let mut worst = (0.0, (0.0, 0.0));
    for p in a {
        let d = segs.iter().map(|(s, e)| seg_dist(*p, *s, *e)).fold(f64::INFINITY, f64::min);
        if d > worst.0 {
            worst = (d, *p);
        }
    }
    worst
}

fn main() {
    let a: Vec<String> = std::env::args().collect();
    let inspect: serde_json::Value = serde_json::from_str(&std::fs::read_to_string(&a[1]).unwrap()).unwrap();
    let svg: serde_json::Value = serde_json::from_str(&std::fs::read_to_string(&a[2]).unwrap()).unwrap();
    let mine = sketch_print::curves::drawing(&inspect);
    let theirs = sketch_print::svg::parse(svg["svg"].as_str().unwrap()).unwrap();
    println!("size: mine {:.4} x {:.4}, SolidCraft's {:.4} x {:.4}", mine.width, mine.height, theirs.width, theirs.height);
    // Both put (0, 0) at the top left; line them up on the bottom edge, which the text sets.
    let t = samples(&theirs);
    let base = samples(&mine);
    // The two place (0, 0) by their own bounds; find the vertical shift that lines them up.
    let mut best = (f64::INFINITY, 0.0, 0.0);
    for i in -20..=20 {
        for k in -20..=20 {
            let (dx, dy) = (i as f64 * 0.001, k as f64 * 0.001);
            let m: Vec<_> = base.iter().step_by(40).map(|(x, y)| (x + dx, y + dy)).collect();
            let d = furthest(&m, &t).0;
            if d < best.0 {
                best = (d, dx, dy);
            }
        }
    }
    println!("shift lining them up: {:.4}, {:.4} mm", best.1, best.2);
    let m: Vec<_> = base.iter().map(|(x, y)| (x + best.1, y + best.2)).collect();
    let (d1, p1) = furthest(&m, &t);
    let (d2, p2) = furthest(&t, &m);
    println!("furthest of mine from SolidCraft's: {d1:.4} mm at {p1:?}");
    println!("furthest of SolidCraft's from mine: {d2:.4} mm at {p2:?}");
    let near = |v: &[(f64, f64)], q: (f64, f64)| {
        let mut w: Vec<_> = v.iter().map(|p| ((p.0 - q.0).hypot(p.1 - q.1), *p)).collect();
        w.sort_by(|a, b| a.0.total_cmp(&b.0));
        w.into_iter().take(3).collect::<Vec<_>>()
    };
    println!("mine near it: {:?}", near(&m, p2));
    println!("theirs near it: {:?}", near(&t, p2));
}
