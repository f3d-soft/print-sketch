//! Lays a drawing out at actual size on pages of the chosen paper, tiled when it is larger than
//! one page, and writes the PDF.

use crate::svg::{Drawing, Op};
use std::fmt::Write as _;

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Orientation {
    Auto,
    Portrait,
    Landscape,
}

#[derive(Clone, Debug)]
pub struct Options {
    /// Paper width and height in mm, portrait.
    pub paper: (f64, f64),
    pub paper_name: String,
    pub orientation: Orientation,
    pub margin: f64,
    pub overlap: f64,
    pub line: f64,
}

pub struct Info {
    pub design: String,
    pub sketch: String,
}

/// The strip at the foot of every page for the scale bars and the notes (mm).
const FOOTER: f64 = 19.0;
/// Text sizes in mm (7 pt and 9 pt).
const SMALL: f64 = 7.0 * 25.4 / 72.0;
const LABEL: f64 = 9.0 * 25.4 / 72.0;

pub struct Layout {
    pub page: (f64, f64),
    pub cols: usize,
    pub rows: usize,
    /// The drawing area of one page (mm).
    pub area: (f64, f64),
    /// Where the first tile's top left lies in the drawing (mm, Y down).
    pub origin: (f64, f64),
    pub landscape: bool,
}

fn tiles(size: f64, area: f64, overlap: f64) -> usize {
    if size <= area {
        1
    } else {
        ((size - overlap) / (area - overlap)).ceil().max(1.0) as usize
    }
}

pub fn layout(d: &Drawing, o: &Options) -> Result<Layout, String> {
    let try_page = |landscape: bool| -> Result<Layout, String> {
        let (w, h) = if landscape { (o.paper.1, o.paper.0) } else { o.paper };
        let area = (w - 2.0 * o.margin, h - 2.0 * o.margin - FOOTER);
        if area.0 < 2.0 * o.overlap + 20.0 || area.1 < 2.0 * o.overlap + 20.0 {
            return Err("the margins and overlap leave too little of the page to draw on".into());
        }
        let cols = tiles(d.width, area.0, o.overlap);
        let rows = tiles(d.height, area.1, o.overlap);
        let covered = |n: usize, a: f64| n as f64 * (a - o.overlap) + o.overlap;
        let start = |n: usize, a: f64, size: f64| if n == 1 { (size - a) / 2.0 } else { (size - covered(n, a)) / 2.0 };
        // On one page the sketch goes in the middle of the whole sheet, not of the area above the
        // footer: half the footer lower, as far as the area lets it (its bottom stays above the
        // footer). Across, the margins are even, so the area's middle is the sheet's.
        let top = if rows == 1 {
            ((d.height - area.1) / 2.0 - FOOTER / 2.0).max(d.height - area.1)
        } else {
            start(rows, area.1, d.height)
        };
        Ok(Layout { page: (w, h), cols, rows, area, origin: (start(cols, area.0, d.width), top), landscape })
    };
    Ok(match o.orientation {
        Orientation::Portrait => try_page(false)?,
        Orientation::Landscape => try_page(true)?,
        Orientation::Auto => {
            let p = try_page(false)?;
            let l = try_page(true)?;
            let (np, nl) = (p.cols * p.rows, l.cols * l.rows);
            if nl < np || (nl == np && d.width > d.height) {
                l
            } else {
                p
            }
        }
    })
}

fn n(v: f64) -> String {
    let mut s = format!("{v:.4}");
    while s.contains('.') && (s.ends_with('0') || s.ends_with('.')) {
        s.pop();
    }
    if s == "-0" {
        s = "0".into();
    }
    s
}

/// A PDF string in WinAnsi encoding.
fn text(s: &str) -> String {
    let mut out = String::from("(");
    for c in s.chars() {
        match c {
            '(' | ')' | '\\' => {
                out.push('\\');
                out.push(c);
            }
            ' '..='~' => out.push(c),
            '×' => out.push_str("\\327"),
            '–' => out.push_str("\\226"),
            '—' => out.push_str("\\227"),
            '°' => out.push_str("\\260"),
            '·' => out.push_str("\\267"),
            _ => out.push('?'),
        }
    }
    out.push(')');
    out
}

/// About how wide Helvetica text is (mm), for placing it.
fn width(s: &str, size: f64) -> f64 {
    s.chars().count() as f64 * size * 0.52
}

fn put(c: &mut String, font: &str, size: f64, x: f64, y: f64, s: &str) {
    let _ = writeln!(c, "BT /{font} {} Tf {} {} Td {} Tj ET", n(size), n(x), n(y), text(s));
}

fn page_name(row: usize, col: usize, l: &Layout) -> String {
    if l.cols * l.rows == 1 {
        return String::new();
    }
    let mut r = String::new();
    let mut k = row;
    loop {
        r.insert(0, (b'A' + (k % 26) as u8) as char);
        if k < 26 {
            break;
        }
        k = k / 26 - 1;
    }
    format!("{r}{}", col + 1)
}

fn target(c: &mut String, x: f64, y: f64) {
    let r = 3.0;
    let k = 0.5523 * r;
    let _ = writeln!(
        c,
        "{} {} m {} {} {} {} {} {} c {} {} {} {} {} {} c {} {} {} {} {} {} c {} {} {} {} {} {} c h S",
        n(x + r), n(y),
        n(x + r), n(y + k), n(x + k), n(y + r), n(x), n(y + r),
        n(x - k), n(y + r), n(x - r), n(y + k), n(x - r), n(y),
        n(x - r), n(y - k), n(x - k), n(y - r), n(x), n(y - r),
        n(x + k), n(y - r), n(x + r), n(y - k), n(x + r), n(y)
    );
    let _ = writeln!(c, "{} {} m {} {} l {} {} m {} {} l S", n(x - 5.0), n(y), n(x + 5.0), n(y), n(x), n(y - 5.0), n(x), n(y + 5.0));
}

fn page(d: &Drawing, o: &Options, info: &Info, l: &Layout, row: usize, col: usize) -> String {
    let (pw, ph) = l.page;
    let (aw, ah) = l.area;
    let m = o.margin;
    let step = (aw - o.overlap, ah - o.overlap);
    let tx = l.origin.0 + col as f64 * step.0;
    let ty = l.origin.1 + row as f64 * step.1;
    let tiled = l.cols * l.rows > 1;
    let mut c = String::new();
    // Work in mm.
    let k = 72.0 / 25.4;
    let _ = writeln!(c, "{} 0 0 {} 0 0 cm 1 J 1 j", n(k), n(k));
    // The drawing area's edge, faint.
    let _ = writeln!(c, "q 0.75 G 0.1 w {} {} {} {} re S Q", n(m), n(m + FOOTER), n(aw), n(ah));
    // The sketch, clipped to this page's part of it, Y down from the area's top left.
    let _ = writeln!(c, "q {} {} {} {} re W n", n(m), n(m + FOOTER), n(aw), n(ah));
    let _ = writeln!(c, "1 0 0 -1 {} {} cm", n(m - tx), n(ph - m + ty));
    let _ = writeln!(c, "0 G {} w", n(o.line));
    for p in &d.paths {
        for op in p {
            let _ = match *op {
                Op::M(x, y) => writeln!(c, "{} {} m", n(x), n(y)),
                Op::L(x, y) => writeln!(c, "{} {} l", n(x), n(y)),
                Op::C(a, b, e, f, x, y) => writeln!(c, "{} {} {} {} {} {} c", n(a), n(b), n(e), n(f), n(x), n(y)),
                Op::Z => writeln!(c, "h"),
            };
        }
        let _ = writeln!(c, "S");
    }
    if tiled {
        // Alignment targets in the middle of each overlap, on both pages that share it, and a
        // dashed trim line on the page that goes on top (the right or lower one).
        let _ = writeln!(c, "0.15 w 0 0 1 RG");
        for s in 0..l.cols.saturating_sub(1) {
            let xm = l.origin.0 + (s + 1) as f64 * step.0 + o.overlap / 2.0;
            for r in 0..l.rows {
                let y0 = l.origin.1 + r as f64 * step.1;
                for f in [0.25, 0.75] {
                    target(&mut c, xm, y0 + ah * f);
                }
            }
            if s + 1 == col {
                let _ = writeln!(c, "[2 1.5] 0 d {} {} m {} {} l S [] 0 d", n(xm), n(ty), n(xm), n(ty + ah));
            }
        }
        for s in 0..l.rows.saturating_sub(1) {
            let ym = l.origin.1 + (s + 1) as f64 * step.1 + o.overlap / 2.0;
            for q in 0..l.cols {
                let x0 = l.origin.0 + q as f64 * step.0;
                for f in [0.25, 0.75] {
                    target(&mut c, x0 + aw * f, ym);
                }
            }
            if s + 1 == row {
                let _ = writeln!(c, "[2 1.5] 0 d {} {} m {} {} l S [] 0 d", n(tx), n(ym), n(tx + aw), n(ym));
            }
        }
    }
    let _ = writeln!(c, "Q");
    if tiled {
        // Which page joins on each side, just inside the area's edge.
        let _ = writeln!(c, "q 0 0 1 rg");
        let top = ph - m;
        let mid_x = m + aw / 2.0;
        let mid_y = m + FOOTER + ah / 2.0;
        if col > 0 {
            put(&mut c, "F1", SMALL, m + 1.0, mid_y, &format!("< {}", page_name(row, col - 1, l)));
        }
        if col + 1 < l.cols {
            let s = format!("{} >", page_name(row, col + 1, l));
            put(&mut c, "F1", SMALL, m + aw - 1.0 - width(&s, SMALL), mid_y, &s);
        }
        if row > 0 {
            let s = format!("^ {}", page_name(row - 1, col, l));
            put(&mut c, "F1", SMALL, mid_x - width(&s, SMALL) / 2.0, top - 1.0 - SMALL, &s);
        }
        if row + 1 < l.rows {
            let s = format!("v {}", page_name(row + 1, col, l));
            put(&mut c, "F1", SMALL, mid_x - width(&s, SMALL) / 2.0, m + FOOTER + 1.0, &s);
        }
        let _ = writeln!(c, "Q");
    }
    // Scale bars: 100 mm in 10 mm steps, and 4 in in half inches.
    let bx = m;
    let _ = writeln!(c, "0 G 0 g 0.2 w");
    let bar = |c: &mut String, y: f64, len: f64, ticks: usize, labels: [&str; 3]| {
        let _ = writeln!(c, "{} {} m {} {} l S", n(bx), n(y), n(bx + len), n(y));
        for i in 0..=ticks {
            let x = bx + len * i as f64 / ticks as f64;
            let h = if i % (ticks / 2) == 0 { 2.5 } else { 1.5 };
            let _ = writeln!(c, "{} {} m {} {} l S", n(x), n(y), n(x), n(y + h));
        }
        // Alternate filled blocks, so the bar reads at a glance.
        for i in (0..ticks).step_by(2) {
            let x = bx + len * i as f64 / ticks as f64;
            let _ = writeln!(c, "{} {} {} {} re f", n(x), n(y - 0.8), n(len / ticks as f64), n(0.8));
        }
        put(c, "F1", SMALL, bx, y + 3.0, labels[0]);
        put(c, "F1", SMALL, bx + len / 2.0 - 1.0, y + 3.0, labels[1]);
        put(c, "F1", SMALL, bx + len - width(labels[2], SMALL) + 1.0, y + 3.0, labels[2]);
    };
    bar(&mut c, m + 11.0, 100.0, 10, ["0", "50", "100 mm"]);
    bar(&mut c, m + 2.5, 101.6, 8, ["0", "2", "4 in"]);
    // Notes beside the bars.
    let tx0 = m + 108.0;
    let mut y = m + FOOTER - LABEL - 0.5;
    let name = page_name(row, col, l);
    let head = if tiled {
        format!("Page {name} of {} ({} × {})", l.cols * l.rows, l.rows, l.cols)
    } else {
        "Actual size".to_string()
    };
    put(&mut c, "F2", LABEL, tx0, y, &head);
    y -= SMALL + 1.0;
    let size = format!(
        "{} · {} · {} × {} mm ({} × {} in)",
        info.sketch,
        info.design,
        n((d.width * 10.0).round() / 10.0),
        n((d.height * 10.0).round() / 10.0),
        n((d.width / 25.4 * 100.0).round() / 100.0),
        n((d.height / 25.4 * 100.0).round() / 100.0)
    );
    let room = pw - m - tx0;
    let mut lines = vec![size];
    lines.push(format!("{} {}: print at Actual size / 100%, not Fit.", o.paper_name, if l.landscape { "landscape" } else { "portrait" }));
    lines.push("Check the bars with a ruler: 100 mm and 4 in.".into());
    if tiled {
        lines.push("Trim the dashed line, lay it over the next page, match the targets.".into());
    }
    for s in lines {
        // Shorten what does not fit rather than run off the page.
        let mut s = s;
        while width(&s, SMALL) > room && s.len() > 4 {
            s.pop();
        }
        put(&mut c, "F1", SMALL, tx0, y, &s);
        y -= SMALL + 0.6;
    }
    c
}

pub fn render(d: &Drawing, o: &Options, info: &Info) -> Result<Vec<u8>, String> {
    if d.paths.is_empty() {
        return Err("the sketch has nothing to print (construction curves are left out)".into());
    }
    let l = layout(d, o)?;
    let pages = l.cols * l.rows;
    if pages > 400 {
        return Err(format!("the sketch would take {pages} pages: choose larger paper"));
    }
    let k = 72.0 / 25.4;
    let mut objs: Vec<Vec<u8>> = Vec::new();
    // 1 catalog, 2 pages, 3 and 4 fonts, then a page and its content for each page.
    let kids: Vec<String> = (0..pages).map(|i| format!("{} 0 R", 5 + 2 * i)).collect();
    objs.push(b"<< /Type /Catalog /Pages 2 0 R /ViewerPreferences << /PrintScaling /None >> >>".to_vec());
    objs.push(format!("<< /Type /Pages /Count {pages} /Kids [{}] >>", kids.join(" ")).into_bytes());
    objs.push(b"<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica /Encoding /WinAnsiEncoding >>".to_vec());
    objs.push(b"<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica-Bold /Encoding /WinAnsiEncoding >>".to_vec());
    for row in 0..l.rows {
        for col in 0..l.cols {
            let id = 5 + 2 * objs.len().saturating_sub(4) / 2;
            let content = page(d, o, info, &l, row, col);
            objs.push(
                format!(
                    "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 {} {}] /Resources << /Font << /F1 3 0 R /F2 4 0 R >> >> /Contents {} 0 R >>",
                    n(l.page.0 * k),
                    n(l.page.1 * k),
                    id + 1
                )
                .into_bytes(),
            );
            let mut s = format!("<< /Length {} >>\nstream\n", content.len()).into_bytes();
            s.extend_from_slice(content.as_bytes());
            s.extend_from_slice(b"\nendstream");
            objs.push(s);
        }
    }
    let mut out = b"%PDF-1.4\n%\xe2\xe3\xcf\xd3\n".to_vec();
    let mut at = Vec::new();
    for (i, o) in objs.iter().enumerate() {
        at.push(out.len());
        out.extend_from_slice(format!("{} 0 obj\n", i + 1).as_bytes());
        out.extend_from_slice(o);
        out.extend_from_slice(b"\nendobj\n");
    }
    let xref = out.len();
    out.extend_from_slice(format!("xref\n0 {}\n0000000000 65535 f \n", objs.len() + 1).as_bytes());
    for a in at {
        out.extend_from_slice(format!("{a:010} 00000 n \n").as_bytes());
    }
    out.extend_from_slice(
        format!("trailer\n<< /Size {} /Root 1 0 R >>\nstartxref\n{xref}\n%%EOF\n", objs.len() + 1).as_bytes(),
    );
    Ok(out)
}

pub fn paper(name: &str) -> Option<((f64, f64), &'static str)> {
    Some(match name {
        "letter" => ((215.9, 279.4), "Letter"),
        "a4" => ((210.0, 297.0), "A4"),
        "legal" => ((215.9, 355.6), "Legal"),
        "tabloid" => ((279.4, 431.8), "Tabloid"),
        "a3" => ((297.0, 420.0), "A3"),
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn opts() -> Options {
        Options {
            paper: (215.9, 279.4),
            paper_name: "Letter".into(),
            orientation: Orientation::Auto,
            margin: 10.0,
            overlap: 15.0,
            line: 0.2,
        }
    }

    fn drawing(w: f64, h: f64) -> Drawing {
        Drawing { width: w, height: h, paths: vec![vec![Op::M(0.0, 0.0), Op::L(w, h)]] }
    }

    #[test]
    fn small_sketch_is_one_page() {
        let l = layout(&drawing(92.0, 60.0), &opts()).unwrap();
        assert_eq!((l.cols, l.rows), (1, 1));
    }

    #[test]
    fn wide_sketch_turns_the_page() {
        // 230 mm wide fits a landscape Letter page (259.4 mm of area) but not a portrait one.
        let l = layout(&drawing(230.0, 100.0), &opts()).unwrap();
        assert!(l.landscape);
        assert_eq!(l.cols * l.rows, 1);
    }

    #[test]
    fn large_sketch_tiles_and_covers_it() {
        let d = drawing(600.0, 400.0);
        let o = opts();
        let l = layout(&d, &o).unwrap();
        assert!(l.cols * l.rows > 1);
        let covered_w = l.cols as f64 * (l.area.0 - o.overlap) + o.overlap;
        let covered_h = l.rows as f64 * (l.area.1 - o.overlap) + o.overlap;
        assert!(covered_w >= 600.0 && covered_h >= 400.0);
        assert!(l.origin.0 <= 0.0 && l.origin.1 <= 0.0);
        let pdf = render(&d, &o, &Info { design: "d".into(), sketch: "s".into() }).unwrap();
        assert!(pdf.starts_with(b"%PDF-1.4"));
    }

    #[test]
    fn page_names() {
        let l = Layout { page: (1.0, 1.0), cols: 3, rows: 30, area: (1.0, 1.0), origin: (0.0, 0.0), landscape: false };
        assert_eq!(page_name(0, 0, &l), "A1");
        assert_eq!(page_name(1, 2, &l), "B3");
        assert_eq!(page_name(26, 0, &l), "AA1");
    }
}

#[cfg(test)]
mod centring {
    use super::*;

    fn opts() -> Options {
        Options { paper: (215.9, 279.4), paper_name: "Letter".into(), orientation: Orientation::Portrait, margin: 10.0, overlap: 15.0, line: 0.2 }
    }

    /// Where the drawing's middle lands on the sheet, from the top left (mm).
    fn middle(d: &Drawing, l: &Layout, o: &Options) -> (f64, f64) {
        (o.margin + d.width / 2.0 - l.origin.0, o.margin + d.height / 2.0 - l.origin.1)
    }

    #[test]
    fn small_sketch_sits_in_the_middle_of_the_sheet() {
        let d = Drawing { width: 92.0, height: 60.0, paths: vec![] };
        let o = opts();
        let l = layout(&d, &o).unwrap();
        let (x, y) = middle(&d, &l, &o);
        assert!((x - 215.9 / 2.0).abs() < 1e-9 && (y - 279.4 / 2.0).abs() < 1e-9, "{x}, {y}");
    }

    #[test]
    fn a_sketch_that_only_just_fits_stays_above_the_footer() {
        let o = opts();
        let ah = 279.4 - 20.0 - FOOTER;
        let d = Drawing { width: 100.0, height: ah - 2.0, paths: vec![] };
        let l = layout(&d, &o).unwrap();
        // Its bottom is at the area's bottom: moved down by 1 mm, not by half the footer.
        assert!((d.height - l.origin.1 - ah).abs() < 1e-9);
    }
}
