# Sketch Print and Print Sketch

Two SolidCraft plugins and a small Windows helper for printing a sketch at actual size, as a
full-size template. A sketch larger than the paper is tiled over several pages; one that fits sits
in the middle of the sheet.

- **Print Sketch** (`print-sketch/`, built with `--features print`): a *Print sketch* button on the
  Sketch ribbon tab and in the File menu. It lays the sketch out as a PDF and writes it into the
  folder granted at install, `%TEMP%\SolidCraft Print`.
- **SolidCraft Print Helper** (`helper/`, installer in `installer/`): starts at logon, sits in the
  tray, sees each PDF there, shows the Windows print dialog (already on the PDF's paper and
  orientation, with page ranges for tiled prints), prints each page at the printer's resolution and
  exact size, centred on the paper, and deletes the PDF, printed or cancelled.
- **Sketch Print** (the exporter, the default build): File › Export › *Sketch at actual size (PDF)*,
  for a PDF to keep. Built, but not shipped since 0.3.1: Print Sketch is the one button, and the
  helper takes Sketch Print out of SolidCraft where an earlier version put it.

## Why a PDF and not the print dialog

A SolidCraft plugin is a WebAssembly component without WASI: it can run SolidCraft's commands and
nothing else, so it cannot reach Windows, a printer or the print dialog. An exporter may only read
the design and hand back the bytes of the file the user chose. SolidCraft itself has no print
command. So the plugins write a PDF: Print Sketch hands it to the helper, which prints it; the
exporter's is yours to print from a PDF viewer. A command plugin may write into a folder the user
grants at install; that folder is how the helper hears of each print.

## Installing

1. Run `dist/SolidCraft-Print-Helper-<version>-setup.exe` (it starts the helper and sets it to start
   at logon; the plugin zips are put in its `plugins` folder).
2. SolidCraft › Preferences › Plugins › Install plugin…: `print-sketch-<version>.zip`, and for its
   folder `SolidCraft Print` inside your TEMP folder (`%TEMP%`; the helper's tray menu *Open the print
   folder* shows where it is). The helper does this by itself when it starts.

## Using the exporter

1. In SolidCraft: File › Export › **Sketch at actual size (PDF)**.
2. Options: the sketch (empty: the one being edited, or the only one), the paper (Letter, A4,
   Legal, Tabloid, A3), orientation (Auto picks the fewest pages), the margin the printer can't
   reach, the overlap between tiled pages, and the line width.
3. Open the PDF and print at **Actual size / 100%**, not *Fit*. (The PDF asks viewers not to
   scale it, but check the setting.)
4. Measure the scale bars at the foot of every page: 100 mm and 4 in.

Tiled pages are named A1, A2, … (row letter, column number); each edge names the page that joins
there. Trim the dashed line off the right or lower page, lay it over its neighbour, line up the
blue targets in the overlap, and tape.

Construction curves are left out. Curves are drawn as SolidCraft draws them: lines, circles, arcs,
ellipses, conics (text too), fit splines (natural, closed, with tangent handles) and control
splines (open, closed, with their own knots and weights). Checked against SolidCraft's own
`sketch.export_svg`: within 0.011 mm (0.0005 mm for fit splines).

## Building

Needs Rust with the `wasm32-unknown-unknown` target and `wasm-tools`.

    sh build.sh                 # both plugins: dist/<id>/ and dist/<id>-<version>.zip
    (cd helper && cargo build --release)
    makensis installer/helper.nsi   # dist/SolidCraft-Print-Helper-<version>-setup.exe
    cargo test                  # layout, curves and SVG reading
    solidcraft-cli plugin check dist/sketch-print
    solidcraft-cli plugin test dist/sketch-print

`examples/render.rs` makes a PDF from a saved `sketch.inspect` reply off the app, and
`examples/compare.rs` compares the plugin's curves with SolidCraft's SVG of the same sketch.

`wit/plugin.wit` is the part both plugins use of SolidCraft 0.60.1's `crates/craft-plugin/wit/plugin.wit`
(wit-bindgen 0.36 can't read the newer parts of the full file).

The helper's log is `%LOCALAPPDATA%\SolidCraft Print Helper\helper.log`. For a test without paper,
`scprint-helper.exe --print-to "Microsoft Print to PDF" in.pdf out.pdf` prints with no dialog.
