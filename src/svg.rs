//! Reads the SVG that `sketch.export_svg` writes: its size in mm and its paths, as moves, lines
//! and cubic curves (arcs and quadratics are turned into cubics, which PDF draws).

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Op {
    M(f64, f64),
    L(f64, f64),
    C(f64, f64, f64, f64, f64, f64),
    Z,
}

#[derive(Debug, Default)]
pub struct Drawing {
    /// Size of the drawing in mm (the SVG's viewBox, which `export_svg` makes 1:1 in mm).
    pub width: f64,
    pub height: f64,
    /// Every path, in mm, Y pointing down, (0, 0) at the drawing's top left.
    pub paths: Vec<Vec<Op>>,
}

pub fn parse(svg: &str) -> Result<Drawing, String> {
    let root = tag(svg, "svg").ok_or("the sketch's SVG has no <svg> element")?;
    let mut d = Drawing::default();
    let (mut ox, mut oy) = (0.0, 0.0);
    if let Some(vb) = attr(root, "viewBox") {
        let n = numbers(vb);
        if n.len() == 4 {
            ox = n[0];
            oy = n[1];
            d.width = n[2];
            d.height = n[3];
        }
    }
    if d.width <= 0.0 || d.height <= 0.0 {
        d.width = attr(root, "width").map(length_mm).unwrap_or(0.0);
        d.height = attr(root, "height").map(length_mm).unwrap_or(0.0);
    }
    let mut rest = svg;
    while let Some(i) = rest.find('<') {
        rest = &rest[i + 1..];
        let end = rest.find('>').unwrap_or(rest.len());
        let el = &rest[..end];
        let name: String = el.chars().take_while(|c| c.is_ascii_alphanumeric()).collect();
        let mut p = Vec::new();
        match name.as_str() {
            "path" => {
                if let Some(data) = attr(el, "d") {
                    p = path(data)?;
                }
            }
            "circle" | "ellipse" => {
                let cx = num_attr(el, "cx");
                let cy = num_attr(el, "cy");
                let (rx, ry) = if name == "circle" {
                    (num_attr(el, "r"), num_attr(el, "r"))
                } else {
                    (num_attr(el, "rx"), num_attr(el, "ry"))
                };
                if rx > 0.0 && ry > 0.0 {
                    p.push(Op::M(cx + rx, cy));
                    let mut at = (cx + rx, cy);
                    for to in [(cx, cy + ry), (cx - rx, cy), (cx, cy - ry), (cx + rx, cy)] {
                        arc(&mut p, at, rx, ry, 0.0, false, true, to);
                        at = to;
                    }
                    p.push(Op::Z);
                }
            }
            "line" => {
                p.push(Op::M(num_attr(el, "x1"), num_attr(el, "y1")));
                p.push(Op::L(num_attr(el, "x2"), num_attr(el, "y2")));
            }
            "polyline" | "polygon" => {
                let n = attr(el, "points").map(numbers).unwrap_or_default();
                for (k, xy) in n.chunks_exact(2).enumerate() {
                    p.push(if k == 0 { Op::M(xy[0], xy[1]) } else { Op::L(xy[0], xy[1]) });
                }
                if name == "polygon" && !p.is_empty() {
                    p.push(Op::Z);
                }
            }
            _ => {}
        }
        if !p.is_empty() {
            for op in p.iter_mut() {
                shift(op, -ox, -oy);
            }
            d.paths.push(p);
        }
    }
    Ok(d)
}

fn shift(op: &mut Op, dx: f64, dy: f64) {
    match op {
        Op::M(x, y) | Op::L(x, y) => {
            *x += dx;
            *y += dy;
        }
        Op::C(a, b, c, e, x, y) => {
            *a += dx;
            *b += dy;
            *c += dx;
            *e += dy;
            *x += dx;
            *y += dy;
        }
        Op::Z => {}
    }
}

/// The text of the first `<name ...>` element's attributes.
fn tag<'a>(s: &'a str, name: &str) -> Option<&'a str> {
    let open = format!("<{name}");
    let mut from = 0;
    while let Some(i) = s[from..].find(&open) {
        let at = from + i + open.len();
        let next = s[at..].chars().next();
        if matches!(next, Some(c) if c.is_whitespace() || c == '>' || c == '/') {
            let end = s[at..].find('>').map(|e| at + e).unwrap_or(s.len());
            return Some(&s[at..end]);
        }
        from = at;
    }
    None
}

fn attr<'a>(el: &'a str, name: &str) -> Option<&'a str> {
    let mut from = 0;
    while let Some(i) = el[from..].find(name) {
        let at = from + i;
        let before = el[..at].chars().next_back();
        let after = el[at + name.len()..].trim_start();
        if matches!(before, Some(c) if c.is_whitespace()) && after.starts_with('=') {
            let v = after[1..].trim_start();
            let q = v.chars().next()?;
            if q == '"' || q == '\'' {
                let body = &v[1..];
                return body.find(q).map(|e| &body[..e]);
            }
        }
        from = at + name.len();
    }
    None
}

fn num_attr(el: &str, name: &str) -> f64 {
    attr(el, name).and_then(|v| numbers(v).first().copied()).unwrap_or(0.0)
}

fn length_mm(v: &str) -> f64 {
    let n = numbers(v).first().copied().unwrap_or(0.0);
    let v = v.trim();
    if v.ends_with("mm") {
        n
    } else if v.ends_with("cm") {
        n * 10.0
    } else if v.ends_with("in") {
        n * 25.4
    } else if v.ends_with("pt") {
        n * 25.4 / 72.0
    } else {
        n * 25.4 / 96.0
    }
}

fn numbers(s: &str) -> Vec<f64> {
    let mut t = Tokens { s: s.as_bytes(), i: 0 };
    let mut out = Vec::new();
    while let Some(n) = t.number() {
        out.push(n);
    }
    out
}

struct Tokens<'a> {
    s: &'a [u8],
    i: usize,
}

impl Tokens<'_> {
    fn skip(&mut self) {
        while self.i < self.s.len() && (self.s[self.i].is_ascii_whitespace() || self.s[self.i] == b',') {
            self.i += 1;
        }
    }
    fn command(&mut self) -> Option<u8> {
        self.skip();
        let c = *self.s.get(self.i)?;
        if c.is_ascii_alphabetic() && c != b'e' && c != b'E' {
            self.i += 1;
            Some(c)
        } else {
            None
        }
    }
    fn number(&mut self) -> Option<f64> {
        self.skip();
        let start = self.i;
        let s = self.s;
        let mut j = self.i;
        if j < s.len() && (s[j] == b'+' || s[j] == b'-') {
            j += 1;
        }
        let mut dot = false;
        let mut digits = false;
        while j < s.len() && (s[j].is_ascii_digit() || (s[j] == b'.' && !dot)) {
            if s[j] == b'.' {
                dot = true;
            } else {
                digits = true;
            }
            j += 1;
        }
        if !digits {
            return None;
        }
        if j < s.len() && (s[j] == b'e' || s[j] == b'E') {
            let mut k = j + 1;
            if k < s.len() && (s[k] == b'+' || s[k] == b'-') {
                k += 1;
            }
            if k < s.len() && s[k].is_ascii_digit() {
                while k < s.len() && s[k].is_ascii_digit() {
                    k += 1;
                }
                j = k;
            }
        }
        self.i = j;
        std::str::from_utf8(&s[start..j]).ok()?.parse().ok()
    }
    fn flag(&mut self) -> Option<bool> {
        self.skip();
        let c = *self.s.get(self.i)?;
        if c == b'0' || c == b'1' {
            self.i += 1;
            Some(c == b'1')
        } else {
            None
        }
    }
    fn at_end(&mut self) -> bool {
        self.skip();
        self.i >= self.s.len()
    }
}

/// The path data `d`, absolute and relative commands alike.
pub fn path(d: &str) -> Result<Vec<Op>, String> {
    let mut t = Tokens { s: d.as_bytes(), i: 0 };
    let mut out = Vec::new();
    let (mut cx, mut cy) = (0.0, 0.0);
    let (mut sx, mut sy) = (0.0, 0.0);
    // The last control point, for S and T.
    let mut last_c: Option<(f64, f64)> = None;
    let mut last_q: Option<(f64, f64)> = None;
    let mut cmd = 0u8;
    loop {
        if t.at_end() {
            break;
        }
        if let Some(c) = t.command() {
            cmd = c;
        } else if cmd == 0 {
            return Err(format!("a path that does not start with a command: {d:.40}"));
        }
        let rel = cmd.is_ascii_lowercase();
        let (bx, by) = if rel { (cx, cy) } else { (0.0, 0.0) };
        let bad = || format!("a path the plugin cannot read near command {}", cmd as char);
        let num = |t: &mut Tokens| t.number().ok_or_else(bad);
        let (mut nc, mut nq) = (None, None);
        match cmd.to_ascii_uppercase() {
            b'M' => {
                let (x, y) = (bx + num(&mut t)?, by + num(&mut t)?);
                out.push(Op::M(x, y));
                (cx, cy, sx, sy) = (x, y, x, y);
                // Pairs after a move are lines.
                cmd = if rel { b'l' } else { b'L' };
            }
            b'L' => {
                let (x, y) = (bx + num(&mut t)?, by + num(&mut t)?);
                out.push(Op::L(x, y));
                (cx, cy) = (x, y);
            }
            b'H' => {
                let x = bx + num(&mut t)?;
                out.push(Op::L(x, cy));
                cx = x;
            }
            b'V' => {
                let y = by + num(&mut t)?;
                out.push(Op::L(cx, y));
                cy = y;
            }
            b'C' => {
                let v: Vec<f64> = (0..6).map(|_| num(&mut t)).collect::<Result<_, _>>()?;
                let (x1, y1, x2, y2, x, y) = (bx + v[0], by + v[1], bx + v[2], by + v[3], bx + v[4], by + v[5]);
                out.push(Op::C(x1, y1, x2, y2, x, y));
                nc = Some((x2, y2));
                (cx, cy) = (x, y);
            }
            b'S' => {
                let v: Vec<f64> = (0..4).map(|_| num(&mut t)).collect::<Result<_, _>>()?;
                let (x1, y1) = last_c.map(|(px, py)| (2.0 * cx - px, 2.0 * cy - py)).unwrap_or((cx, cy));
                let (x2, y2, x, y) = (bx + v[0], by + v[1], bx + v[2], by + v[3]);
                out.push(Op::C(x1, y1, x2, y2, x, y));
                nc = Some((x2, y2));
                (cx, cy) = (x, y);
            }
            b'Q' | b'T' => {
                let (qx, qy) = if cmd.to_ascii_uppercase() == b'Q' {
                    (bx + num(&mut t)?, by + num(&mut t)?)
                } else {
                    last_q.map(|(px, py)| (2.0 * cx - px, 2.0 * cy - py)).unwrap_or((cx, cy))
                };
                let (x, y) = (bx + num(&mut t)?, by + num(&mut t)?);
                out.push(Op::C(
                    cx + 2.0 / 3.0 * (qx - cx),
                    cy + 2.0 / 3.0 * (qy - cy),
                    x + 2.0 / 3.0 * (qx - x),
                    y + 2.0 / 3.0 * (qy - y),
                    x,
                    y,
                ));
                nq = Some((qx, qy));
                (cx, cy) = (x, y);
            }
            b'A' => {
                let rx = num(&mut t)?;
                let ry = num(&mut t)?;
                let rot = num(&mut t)?;
                let large = t.flag().ok_or_else(bad)?;
                let sweep = t.flag().ok_or_else(bad)?;
                let (x, y) = (bx + num(&mut t)?, by + num(&mut t)?);
                arc(&mut out, (cx, cy), rx, ry, rot, large, sweep, (x, y));
                (cx, cy) = (x, y);
            }
            b'Z' => {
                out.push(Op::Z);
                (cx, cy) = (sx, sy);
            }
            _ => return Err(format!("a path command the plugin does not know: {}", cmd as char)),
        }
        last_c = nc;
        last_q = nq;
    }
    Ok(out)
}

/// An SVG arc from `from` to `to` as cubic curves (SVG 1.1 F.6.5), at most a quarter turn each.
#[allow(clippy::too_many_arguments)]
fn arc(out: &mut Vec<Op>, from: (f64, f64), rx: f64, ry: f64, rot_deg: f64, large: bool, sweep: bool, to: (f64, f64)) {
    let (x1, y1) = from;
    let (x2, y2) = to;
    if (x1 - x2).abs() < 1e-12 && (y1 - y2).abs() < 1e-12 {
        return;
    }
    let (mut rx, mut ry) = (rx.abs(), ry.abs());
    if rx < 1e-12 || ry < 1e-12 {
        out.push(Op::L(x2, y2));
        return;
    }
    let phi = rot_deg.to_radians();
    let (sp, cp) = phi.sin_cos();
    let dx = (x1 - x2) / 2.0;
    let dy = (y1 - y2) / 2.0;
    let x1p = cp * dx + sp * dy;
    let y1p = -sp * dx + cp * dy;
    let lam = (x1p * x1p) / (rx * rx) + (y1p * y1p) / (ry * ry);
    if lam > 1.0 {
        let s = lam.sqrt();
        rx *= s;
        ry *= s;
    }
    let num = rx * rx * ry * ry - rx * rx * y1p * y1p - ry * ry * x1p * x1p;
    let den = rx * rx * y1p * y1p + ry * ry * x1p * x1p;
    let mut co = if den > 0.0 { (num / den).max(0.0).sqrt() } else { 0.0 };
    if large == sweep {
        co = -co;
    }
    let cxp = co * rx * y1p / ry;
    let cyp = -co * ry * x1p / rx;
    let ccx = cp * cxp - sp * cyp + (x1 + x2) / 2.0;
    let ccy = sp * cxp + cp * cyp + (y1 + y2) / 2.0;
    let ang = |ux: f64, uy: f64, vx: f64, vy: f64| {
        let a = (ux * vy - uy * vx).atan2(ux * vx + uy * vy);
        a
    };
    let ux = (x1p - cxp) / rx;
    let uy = (y1p - cyp) / ry;
    let vx = (-x1p - cxp) / rx;
    let vy = (-y1p - cyp) / ry;
    let t1 = ang(1.0, 0.0, ux, uy);
    let mut dt = ang(ux, uy, vx, vy);
    if !sweep && dt > 0.0 {
        dt -= std::f64::consts::TAU;
    } else if sweep && dt < 0.0 {
        dt += std::f64::consts::TAU;
    }
    let n = (dt.abs() / std::f64::consts::FRAC_PI_2).ceil().max(1.0) as usize;
    let step = dt / n as f64;
    let k = 4.0 / 3.0 * (step / 4.0).tan();
    let pt = |t: f64| {
        let (s, c) = t.sin_cos();
        (ccx + rx * c * cp - ry * s * sp, ccy + rx * c * sp + ry * s * cp)
    };
    let dpt = |t: f64| {
        let (s, c) = t.sin_cos();
        (-rx * s * cp - ry * c * sp, -rx * s * sp + ry * c * cp)
    };
    for i in 0..n {
        let a = t1 + step * i as f64;
        let b = a + step;
        let (ax, ay) = pt(a);
        let (bx, by) = if i + 1 == n { (x2, y2) } else { pt(b) };
        let (dax, day) = dpt(a);
        let (dbx, dby) = dpt(b);
        out.push(Op::C(ax + k * dax, ay + k * day, bx - k * dbx, by - k * dby, bx, by));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn end(p: &[Op]) -> (f64, f64) {
        match p.last().unwrap() {
            Op::M(x, y) | Op::L(x, y) | Op::C(_, _, _, _, x, y) => (*x, *y),
            Op::Z => panic!(),
        }
    }

    #[test]
    fn full_circle_from_two_arcs() {
        let p = path("M30 45A10 10 0 0 0 10 45A10 10 0 0 0 30 45Z").unwrap();
        // Two half turns, each two quarter cubics.
        assert_eq!(p.iter().filter(|o| matches!(o, Op::C(..))).count(), 4);
        // The first quarter, counter-clockwise on screen (sweep 0) from (30,45): through (20,35).
        match p[1] {
            Op::C(_, _, _, _, x, y) => assert!((x - 20.0).abs() < 1e-9 && (y - 35.0).abs() < 1e-9, "{x},{y}"),
            _ => panic!(),
        }
    }

    #[test]
    fn rotated_ellipse_arc_ends_where_asked() {
        let mut out = Vec::new();
        arc(&mut out, (75.0, 45.0), 15.0, 6.0, 0.0, false, false, (60.0, 39.0));
        assert_eq!(end(&out), (60.0, 39.0));
    }

    #[test]
    fn reads_export_svg() {
        let s = r#"<?xml version="1.0"?><svg xmlns="http://www.w3.org/2000/svg" width="92mm" height="60mm" viewBox="0 0 92 60"><g><path d="M0 60L10 60Q12 50 20 60Z"/></g></svg>"#;
        let d = parse(s).unwrap();
        assert_eq!((d.width, d.height), (92.0, 60.0));
        assert_eq!(d.paths.len(), 1);
        assert_eq!(d.paths[0].len(), 4);
    }
}

#[cfg(test)]
mod ellipse_check {
    #[test]
    fn ellipse_quarters_lie_on_the_ellipse() {
        let p = super::path("M75 45A15 6 0 0 0 60 39A15 6 -180 0 0 45 45A15 6 180 0 0 60 51A15 6 0 0 0 75 45Z").unwrap();
        let mut at = (75.0, 45.0);
        let mut worst: f64 = 0.0;
        for op in &p {
            if let super::Op::C(a, b, c, d, x, y) = *op {
                for i in 0..=20 {
                    let t = i as f64 / 20.0;
                    let u = 1.0 - t;
                    let px = at.0 * u * u * u + a * 3.0 * u * u * t + c * 3.0 * u * t * t + x * t * t * t;
                    let py = at.1 * u * u * u + b * 3.0 * u * u * t + d * 3.0 * u * t * t + y * t * t * t;
                    let e = (((px - 60.0) / 15.0).powi(2) + ((py - 45.0) / 6.0).powi(2)).sqrt() - 1.0;
                    worst = worst.max(e.abs());
                }
                at = (x, y);
            }
        }
        eprintln!("worst relative error {worst}, ops {}", p.len());
        assert!(worst < 1e-3);
    }
}
