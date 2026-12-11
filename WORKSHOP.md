# Print Sketch for SolidCraft

![cover](docs/workshop-cover.png)

Prints a SolidCraft sketch **at actual size (1:1)**, as a full-size paper template. A sketch larger
than the paper is tiled over several pages with alignment marks; one that fits sits in the middle of
the sheet. Every page carries 100 mm and 4 in scale bars, so you can check the print with a ruler.

**Print sketch** is on the Sketch ribbon tab and in the File menu. Pick the paper (Letter, A4, Legal,
Tabloid, A3), the orientation (Auto picks the fewest pages), the margin, the overlap between tiled
pages and the line width; the Windows print dialog then opens on the right paper.

## It needs its small Windows helper

A SolidCraft plugin cannot reach a printer: it can only write a file into a folder you grant it. So
Print Sketch lays the sketch out as a PDF in its folder, and **SolidCraft Print Helper**, a small tray
app, prints it and deletes it.

1. Install the helper: download `Print-Sketch-for-SolidCraft-<version>-setup.exe` from the
   [latest release](https://github.com/f3d-soft/print-sketch/releases/latest) and run it. It starts at
   logon and sets the plugin up with the right folder by itself (it also does this when you installed
   the plugin from the Workshop first).
2. In SolidCraft, open a sketch and press **Print sketch**.

Windows only (the helper uses the Windows print dialog). Needs SolidCraft 0.60 or newer.

## Permissions

- **Write files** in one folder: the PDF it hands to the helper (`SolidCraft Print` in your TEMP folder).
- **Clock**: to give each print job a unique name.

No network access. Source, the helper and the installer: https://github.com/f3d-soft/print-sketch
(Apache-2.0).
