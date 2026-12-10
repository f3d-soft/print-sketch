//! Turns `sketch.inspect`'s curves into paths, as SolidCraft draws them: lines, circles and arcs
//! (counter-clockwise from start to end), ellipses, conics (rational quadratic Béziers), fit
//! splines (natural cubic through the points by chord length; closed ones cyclic C2; tangent
//! handles as SolidCraft stores them) and control splines (clamped B-splines, their own knots
//! and weights when they have them; closed ones uniform cyclic). Construction curves are left out.

use crate::svg::{Drawing, Op};
use serde_json::Value;

type P = (f64, f64);

fn add(a: P, b: P) -> P {
    (a.0 + b.0, a.1 + b.1)
}
fn sub(a: P, b: P) -> P {
    (a.0 - b.0, a.1 - b.1)
}
fn mul(a: P, s: f64) -> P {
    (a.0 * s, a.1 * s)
}
fn dist(a: P, b: P) -> f64 {
    (a.0 - b.0).hypot(a.1 - b.1)
}

fn pt(v: &Value) -> Option<P> {
    let a = v.as_array()?;
    Some((a.first()?.as_f64()?, a.get(1)?.as_f64()?))
}

/// Samples per span of a curve drawn as a polyline (a rational spline, a conic that is not a
/// parabola): a 50 mm span bowing like a circle is then within about a micron.
const SAMPLES: usize = 64;

/// One path in sketch coordinates (mm, Y up).
type Path = Vec<Op>;

fn bezier_arc(out: &mut Path, c: P, u: P, v: P, t0: f64, t1: f64) {
    // The ellipse c + u cos t + v sin t from t0 to t1, in pieces of at most a quarter turn.
    let n = ((t1 - t0).abs() / std::f64::consts::FRAC_PI_4 - 1e-9).ceil().max(1.0) as usize;
    let step = (t1 - t0) / n as f64;
    let k = 4.0 / 3.0 * (step / 4.0).tan();
    let at = |t: f64| add(c, add(mul(u, t.cos()), mul(v, t.sin())));
    let d = |t: f64| add(mul(u, -t.sin()), mul(v, t.cos()));
    for i in 0..n {
        let a = t0 + step * i as f64;
        let b = a + step;
        let (pa, pb) = (at(a), at(b));
        let (c1, c2) = (add(pa, mul(d(a), k)), sub(pb, mul(d(b), k)));
        out.push(Op::C(c1.0, c1.1, c2.0, c2.1, pb.0, pb.1));
    }
}

fn cubic(out: &mut Path, b: [P; 4]) {
    out.push(Op::C(b[1].0, b[1].1, b[2].0, b[2].1, b[3].0, b[3].1));
}

fn polyline(out: &mut Path, pts: &[P]) {
    for p in pts.iter().skip(1) {
        out.push(Op::L(p.0, p.1));
    }
}

/// Second derivatives of the natural cubic through `p` at chord-length parameters, one axis.
fn natural_m(y: &[f64], h: &[f64]) -> Vec<f64> {
    let n = y.len();
    let mut m = vec![0.0; n];
    if n < 3 {
        return m;
    }
    // Tridiagonal system for m[1..n-1], m[0] = m[n-1] = 0 (Thomas algorithm).
    let k = n - 2;
    let mut a = vec![0.0; k];
    let mut b = vec![0.0; k];
    let mut c = vec![0.0; k];
    let mut r = vec![0.0; k];
    for j in 0..k {
        let i = j + 1;
        a[j] = h[i - 1];
        b[j] = 2.0 * (h[i - 1] + h[i]);
        c[j] = h[i];
        r[j] = 6.0 * ((y[i + 1] - y[i]) / h[i] - (y[i] - y[i - 1]) / h[i - 1]);
    }
    for j in 1..k {
        let w = a[j] / b[j - 1];
        b[j] -= w * c[j - 1];
        r[j] -= w * r[j - 1];
    }
    let mut x = vec![0.0; k];
    x[k - 1] = r[k - 1] / b[k - 1];
    for j in (0..k - 1).rev() {
        x[j] = (r[j] - c[j] * x[j + 1]) / b[j];
    }
    m[1..n - 1].copy_from_slice(&x);
    m
}

/// Second derivatives of the closed C2 cubic through the cycle `y` (no repeated closing point),
/// chords `h[i]` from point i to i+1 (wrapping), by dense elimination (at most 500 points).
fn periodic_m(y: &[f64], h: &[f64]) -> Vec<f64> {
    let n = y.len();
    let mut a = vec![vec![0.0; n + 1]; n];
    for i in 0..n {
        let prev = (i + n - 1) % n;
        let next = (i + 1) % n;
        a[i][prev] += h[prev];
        a[i][i] += 2.0 * (h[prev] + h[i]);
        a[i][next] += h[i];
        a[i][n] = 6.0 * ((y[next] - y[i]) / h[i] - (y[i] - y[prev]) / h[prev]);
    }
    for col in 0..n {
        let piv = (col..n).max_by(|&p, &q| a[p][col].abs().total_cmp(&a[q][col].abs())).unwrap();
        a.swap(col, piv);
        let d = a[col][col];
        if d.abs() < 1e-300 {
            continue;
        }
        for row in 0..n {
            if row != col && a[row][col] != 0.0 {
                let f = a[row][col] / d;
                for k in col..=n {
                    a[row][k] -= f * a[col][k];
                }
            }
        }
    }
    (0..n).map(|i| if a[i][i].abs() < 1e-300 { 0.0 } else { a[i][n] / a[i][i] }).collect()
}

/// Bézier pieces of the spline through the fit points `p`: natural, or closed (`p` then ends
/// where it starts).
pub fn fit_beziers(p: &[P], periodic: bool) -> Vec<[P; 4]> {
    if p.len() < 2 {
        return Vec::new();
    }
    let pieces = |q: &[P], h: &[f64], mx: &[f64], my: &[f64], spans: usize| -> Vec<[P; 4]> {
        let n = q.len();
        (0..spans)
            .map(|i| {
                let j = (i + 1) % n;
                let (p0, p1, hi) = (q[i], q[j], h[i]);
                let slope = mul(sub(p1, p0), 1.0 / hi);
                let d0 = sub(slope, (hi * (2.0 * mx[i] + mx[j]) / 6.0, hi * (2.0 * my[i] + my[j]) / 6.0));
                let d1 = add(slope, (hi * (mx[i] + 2.0 * mx[j]) / 6.0, hi * (my[i] + 2.0 * my[j]) / 6.0));
                [p0, add(p0, mul(d0, hi / 3.0)), sub(p1, mul(d1, hi / 3.0)), p1]
            })
            .collect()
    };
    if periodic && p.len() >= 4 && dist(p[0], p[p.len() - 1]) < 1e-9 {
        let q = &p[..p.len() - 1];
        let n = q.len();
        let h: Vec<f64> = (0..n).map(|i| dist(q[i], q[(i + 1) % n]).max(1e-12)).collect();
        let xs: Vec<f64> = q.iter().map(|v| v.0).collect();
        let ys: Vec<f64> = q.iter().map(|v| v.1).collect();
        let (mx, my) = (periodic_m(&xs, &h), periodic_m(&ys, &h));
        return pieces(q, &h, &mx, &my, n);
    }
    let n = p.len();
    let h: Vec<f64> = (0..n - 1).map(|i| dist(p[i], p[i + 1]).max(1e-12)).collect();
    let xs: Vec<f64> = p.iter().map(|v| v.0).collect();
    let ys: Vec<f64> = p.iter().map(|v| v.1).collect();
    let (mx, my) = (natural_m(&xs, &h), natural_m(&ys, &h));
    pieces(p, &h, &mx, &my, n - 1)
}

/// SolidCraft's handle length unit at fit point `i` (a third of the mean neighbouring chord).
fn handle_unit(p: &[P], periodic: bool, i: usize) -> f64 {
    let chord = |a: usize, b: usize| p.get(a).zip(p.get(b)).map(|(x, y)| dist(*x, *y));
    let count = if periodic { p.len().saturating_sub(1) } else { p.len() };
    let before = if i > 0 {
        chord(i - 1, i)
    } else if periodic && count > 0 {
        chord(count - 1, count)
    } else {
        None
    };
    let after = if i + 1 < p.len() { chord(i, i + 1) } else { None };
    let unit = match (before, after) {
        (Some(a), Some(b)) => (a + b) / 2.0,
        (Some(a), None) | (None, Some(a)) => a,
        (None, None) => 1.0,
    } / 3.0;
    if unit.is_finite() {
        unit.max(1e-9)
    } else {
        1.0
    }
}

/// Bézier pieces of a fit spline with tangent handles (SolidCraft's `fit_beziers_with_handles`).
fn handle_beziers(p: &[P], handles: &[P], periodic: bool) -> Option<Vec<[P; 4]>> {
    let count = if periodic { p.len().saturating_sub(1) } else { p.len() };
    if handles.len() != count || p.len() < 2 {
        return None;
    }
    let d: Vec<P> = handles
        .iter()
        .enumerate()
        .map(|(i, h)| {
            let v = if periodic || i + 1 < p.len() { sub(*h, p[i]) } else { sub(p[i], *h) };
            mul(v, 1.0 / handle_unit(p, periodic, i))
        })
        .collect();
    let spans = if periodic { count } else { p.len() - 1 };
    Some(
        (0..spans)
            .map(|i| {
                let next = if i + 1 == count { 0 } else { i + 1 };
                let (s, e) = (p[i], p[i + 1]);
                let chord = dist(s, e).max(1e-9);
                [s, add(s, mul(d[i], chord / 3.0)), sub(e, mul(d[next], chord / 3.0)), e]
            })
            .collect(),
    )
}

/// A point of the (rational) B-spline of `degree` over `cv` with `knots` (n + degree + 1) at `t`.
fn de_boor(cv: &[P], w: &[f64], degree: usize, knots: &[f64], t: f64) -> P {
    let n = cv.len();
    let k = degree;
    let mut s = k;
    while s + 1 < n && knots[s + 1] <= t {
        s += 1;
    }
    let mut d: Vec<(f64, f64, f64)> = (0..=k)
        .map(|j| {
            let i = (j + s - k).min(n - 1);
            let wi = w.get(i).copied().unwrap_or(1.0);
            (cv[i].0 * wi, cv[i].1 * wi, wi)
        })
        .collect();
    for r in 1..=k {
        for j in (r..=k).rev() {
            let i0 = j + s - k;
            let (lo, hi) = (knots[i0], knots[i0 + k + 1 - r]);
            let a = if hi - lo > 1e-15 { (t - lo) / (hi - lo) } else { 0.0 };
            d[j] = (
                d[j - 1].0 * (1.0 - a) + d[j].0 * a,
                d[j - 1].1 * (1.0 - a) + d[j].1 * a,
                d[j - 1].2 * (1.0 - a) + d[j].2 * a,
            );
        }
    }
    let (x, y, ww) = d[k];
    (x / ww, y / ww)
}

fn control_spline(cv: &[P], degree: usize, knots: Option<Vec<f64>>, weights: &[f64], periodic: bool) -> Vec<P> {
    let n = cv.len();
    if n < 2 {
        return cv.to_vec();
    }
    if periodic && knots.is_none() {
        // Uniform cyclic: the control points wrapped, one span per control point.
        let k = degree.max(1);
        let mut wrapped: Vec<P> = cv.to_vec();
        wrapped.extend(cv.iter().take(k).copied());
        let ws: Vec<f64> = if weights.len() == n { weights.iter().chain(weights.iter().take(k)).copied().collect() } else { Vec::new() };
        let m = wrapped.len();
        let knots: Vec<f64> = (0..m + k + 1).map(|i| i as f64).collect();
        let (lo, hi) = (knots[k], knots[m]);
        let total = SAMPLES * n;
        return (0..=total).map(|i| de_boor(&wrapped, &ws, k, &knots, lo + (hi - lo) * i as f64 / total as f64)).collect();
    }
    let k = degree.min(n - 1).max(1);
    let knots = match knots {
        Some(kn) if kn.len() == n + k + 1 => kn,
        _ => {
            let spans = n - k;
            let mut kn = vec![0.0; k + 1];
            kn.extend((1..spans).map(|i| i as f64 / spans as f64));
            kn.extend(std::iter::repeat(1.0).take(k + 1));
            kn
        }
    };
    let (lo, hi) = (knots[k], knots[n]);
    let total = SAMPLES * (n - k).max(1);
    let ws: Vec<f64> = if weights.len() == n { weights.to_vec() } else { Vec::new() };
    (0..=total).map(|i| de_boor(cv, &ws, k, &knots, lo + (hi - lo) * i as f64 / total as f64)).collect()
}

fn conic(a: P, apex: P, b: P, rho: f64) -> Option<Vec<P>> {
    if (rho - 0.5).abs() < 1e-12 {
        return None;
    }
    let w = rho / (1.0 - rho).max(1e-9);
    Some(
        (0..=SAMPLES)
            .map(|i| {
                let t = i as f64 / SAMPLES as f64;
                let (b0, b1, b2) = ((1.0 - t) * (1.0 - t), 2.0 * t * (1.0 - t) * w, t * t);
                let s = b0 + b1 + b2;
                ((a.0 * b0 + apex.0 * b1 + b.0 * b2) / s, (a.1 * b0 + apex.1 * b1 + b.1 * b2) / s)
            })
            .collect(),
    )
}

/// One curve of `sketch.inspect` as a path (sketch coordinates), or `None` when it is
/// construction or has no position.
pub fn curve(c: &Value) -> Option<Path> {
    if c["construction"].as_bool() == Some(true) {
        return None;
    }
    let mut p = Path::new();
    match c["type"].as_str()? {
        "line" => {
            let (a, b) = (pt(&c["start_at"])?, pt(&c["end_at"])?);
            p.push(Op::M(a.0, a.1));
            p.push(Op::L(b.0, b.1));
        }
        "circle" => {
            let (o, r) = (pt(&c["center_at"])?, c["radius"].as_f64()?);
            p.push(Op::M(o.0 + r, o.1));
            bezier_arc(&mut p, o, (r, 0.0), (0.0, r), 0.0, std::f64::consts::TAU);
            p.push(Op::Z);
        }
        "arc" => {
            let (o, a, b) = (pt(&c["center_at"])?, pt(&c["start_at"])?, pt(&c["end_at"])?);
            let r = c["radius"].as_f64().unwrap_or_else(|| dist(o, a));
            let t0 = (a.1 - o.1).atan2(a.0 - o.0);
            let mut t1 = (b.1 - o.1).atan2(b.0 - o.0);
            while t1 <= t0 + 1e-12 {
                t1 += std::f64::consts::TAU;
            }
            p.push(Op::M(a.0, a.1));
            bezier_arc(&mut p, o, (r, 0.0), (0.0, r), t0, t1);
            // End exactly at the arc's end point.
            if let Some(Op::C(_, _, _, _, x, y)) = p.last_mut() {
                *x = b.0;
                *y = b.1;
            }
        }
        "ellipse" => {
            let (o, m, r) = (pt(&c["center_at"])?, pt(&c["major_at"])?, c["minor_radius"].as_f64()?);
            let u = sub(m, o);
            let len = dist(m, o).max(1e-12);
            let v = (-u.1 / len * r, u.0 / len * r);
            p.push(Op::M(m.0, m.1));
            bezier_arc(&mut p, o, u, v, 0.0, std::f64::consts::TAU);
            p.push(Op::Z);
        }
        "conic" => {
            let (a, apex, b) = (pt(&c["start_at"])?, pt(&c["apex_at"])?, pt(&c["end_at"])?);
            let rho = c["rho"].as_f64().unwrap_or(0.5);
            p.push(Op::M(a.0, a.1));
            match conic(a, apex, b, rho) {
                Some(pts) => polyline(&mut p, &pts),
                None => cubic(&mut p, [a, add(a, mul(sub(apex, a), 2.0 / 3.0)), add(b, mul(sub(apex, b), 2.0 / 3.0)), b]),
            }
        }
        "spline" => {
            let pts: Vec<P> = c["points_at"].as_array()?.iter().map(pt).collect::<Option<_>>()?;
            if pts.len() < 2 {
                return None;
            }
            let periodic = c["periodic"].as_bool().unwrap_or(false);
            p.push(Op::M(pts[0].0, pts[0].1));
            if c["control"].as_bool().unwrap_or(false) {
                let knots = c["knots"].as_array().map(|a| a.iter().filter_map(Value::as_f64).collect());
                let weights: Vec<f64> = c["weights"].as_array().map(|a| a.iter().filter_map(Value::as_f64).collect()).unwrap_or_default();
                let degree = c["degree"].as_u64().unwrap_or(3) as usize;
                let s = control_spline(&pts, degree, knots, &weights, periodic);
                if let Some(f) = s.first() {
                    p[0] = Op::M(f.0, f.1);
                }
                polyline(&mut p, &s);
            } else {
                let handles: Vec<P> =
                    c["tangent_handles"].as_array().map(|a| a.iter().filter_map(|h| pt(&h["at"])).collect()).unwrap_or_default();
                let pieces = if handles.is_empty() {
                    fit_beziers(&pts, periodic)
                } else {
                    handle_beziers(&pts, &handles, periodic).unwrap_or_else(|| fit_beziers(&pts, periodic))
                };
                for b in pieces {
                    cubic(&mut p, b);
                }
            }
        }
        _ => return None,
    }
    Some(p)
}

fn bezier_points(a: P, b: [f64; 6], out: &mut Vec<P>) {
    for i in 1..=128 {
        let t = i as f64 / 128.0;
        let u = 1.0 - t;
        let (c0, c1, c2, c3) = (u * u * u, 3.0 * u * u * t, 3.0 * u * t * t, t * t * t);
        out.push((a.0 * c0 + b[0] * c1 + b[2] * c2 + b[4] * c3, a.1 * c0 + b[1] * c1 + b[3] * c2 + b[5] * c3));
    }
}

/// The sketch's curves as a drawing: Y down, (0, 0) at the top left of their bounds, as
/// `sketch.export_svg` places them.
pub fn drawing(inspect: &Value) -> Drawing {
    let paths: Vec<Path> = inspect["curves"].as_array().map(|a| a.iter().filter_map(curve).collect()).unwrap_or_default();
    let mut on: Vec<P> = Vec::new();
    for p in &paths {
        let mut at = (0.0, 0.0);
        for op in p {
            match *op {
                Op::M(x, y) | Op::L(x, y) => {
                    on.push((x, y));
                    at = (x, y);
                }
                Op::C(a, b, c, d, x, y) => {
                    bezier_points(at, [a, b, c, d, x, y], &mut on);
                    at = (x, y);
                }
                Op::Z => {}
            }
        }
    }
    if on.is_empty() {
        return Drawing::default();
    }
    let min_x = on.iter().map(|p| p.0).fold(f64::INFINITY, f64::min);
    let max_x = on.iter().map(|p| p.0).fold(f64::NEG_INFINITY, f64::max);
    let min_y = on.iter().map(|p| p.1).fold(f64::INFINITY, f64::min);
    let max_y = on.iter().map(|p| p.1).fold(f64::NEG_INFINITY, f64::max);
    let flip = |x: f64, y: f64| (x - min_x, max_y - y);
    let paths = paths
        .into_iter()
        .map(|p| {
            p.into_iter()
                .map(|op| match op {
                    Op::M(x, y) => {
                        let (x, y) = flip(x, y);
                        Op::M(x, y)
                    }
                    Op::L(x, y) => {
                        let (x, y) = flip(x, y);
                        Op::L(x, y)
                    }
                    Op::C(a, b, c, d, x, y) => {
                        let (a, b) = flip(a, b);
                        let (c, d) = flip(c, d);
                        let (x, y) = flip(x, y);
                        Op::C(a, b, c, d, x, y)
                    }
                    Op::Z => Op::Z,
                })
                .collect()
        })
        .collect();
    Drawing { width: max_x - min_x, height: max_y - min_y, paths }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn worst_on(p: &Path, f: impl Fn(f64, f64) -> f64) -> f64 {
        let mut at = (0.0, 0.0);
        let mut worst: f64 = 0.0;
        for op in p {
            match *op {
                Op::M(x, y) => at = (x, y),
                Op::C(a, b, c, d, x, y) => {
                    for i in 0..=20 {
                        let t = i as f64 / 20.0;
                        let u = 1.0 - t;
                        let px = at.0 * u * u * u + a * 3.0 * u * u * t + c * 3.0 * u * t * t + x * t * t * t;
                        let py = at.1 * u * u * u + b * 3.0 * u * u * t + d * 3.0 * u * t * t + y * t * t * t;
                        worst = worst.max(f(px, py).abs());
                    }
                    at = (x, y);
                }
                _ => {}
            }
        }
        worst
    }

    #[test]
    fn ellipse_and_arc_lie_on_their_curves() {
        let e = serde_json::json!({"type": "ellipse", "center_at": [40.0, 0.0], "major_at": [55.0, 0.0], "minor_radius": 6.0});
        let p = curve(&e).unwrap();
        let w = worst_on(&p, |x, y| (((x - 40.0) / 15.0).powi(2) + (y / 6.0).powi(2)).sqrt() - 1.0);
        assert!(w < 1e-3, "ellipse off by {w}");
        let a = serde_json::json!({"type": "arc", "center_at": [80.0, 10.0], "start_at": [90.0, 10.0], "end_at": [80.0, 20.0], "radius": 10.0});
        let p = curve(&a).unwrap();
        let w = worst_on(&p, |x, y| ((x - 80.0).hypot(y - 10.0) - 10.0) / 10.0);
        assert!(w < 1e-3, "arc off by {w}");
        // Counter-clockwise: the arc passes the upper right, not the lower left.
        assert!(matches!(p[1], Op::C(a, b, _, _, _, _) if a > 89.0 && b > 10.0));
    }

    #[test]
    fn natural_spline_through_its_points_is_c2() {
        let pts = [(0.0, 30.0), (20.0, 45.0), (40.0, 30.0), (60.0, 40.0)];
        let b = fit_beziers(&pts, false);
        assert_eq!(b.len(), 3);
        for w in b.windows(2) {
            let (a, c) = (w[0], w[1]);
            assert!(dist(a[3], c[0]) < 1e-12);
            // First derivative per unit chord parameter matches across the joint.
            let ha = dist(a[0], a[3]);
            let hc = dist(c[0], c[3]);
            let da = mul(sub(a[3], a[2]), 3.0 / ha);
            let dc = mul(sub(c[1], c[0]), 3.0 / hc);
            assert!(dist(da, dc) < 1e-9, "{da:?} {dc:?}");
        }
    }
}
