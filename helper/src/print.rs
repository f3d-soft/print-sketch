//! Prints a PDF at actual size: the Windows print dialog, set beforehand to the PDF's paper and
//! orientation, then each page rendered by Windows' own PDF engine (Windows.Data.Pdf) at the
//! printer's resolution, in bands, and placed in the middle of the printer's paper.

use std::path::Path;

use windows::core::{HSTRING, PCWSTR};
use windows::Data::Pdf::{PdfDocument, PdfPage, PdfPageRenderOptions};
use windows::Foundation::Rect;
use windows::Graphics::Imaging::{
    BitmapAlphaMode, BitmapDecoder, BitmapEncoder, BitmapPixelFormat, BitmapTransform, ColorManagementMode, ExifOrientationMode,
};
use windows::Storage::StorageFile;
use windows::Storage::Streams::InMemoryRandomAccessStream;
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::Storage::Xps::{EndDoc, EndPage, StartDocW, StartPage, DOCINFOW};
use windows::Win32::System::Memory::{GlobalLock, GlobalUnlock};
use windows::Win32::System::Threading::{AttachThreadInput, GetCurrentThreadId};
use windows::Win32::UI::Controls::Dialogs::*;
use windows::Win32::UI::WindowsAndMessaging::*;

use crate::{message, wide};

pub enum Outcome {
    Printed(usize),
    Cancelled,
}

/// Rows of printer pixels rendered at a time (a band of a 1200 dpi Letter page is about 20 MB).
const BAND: u32 = 512;

struct Doc {
    pages: Vec<(f32, f32)>,
}

fn err(e: windows::core::Error) -> String {
    format!("{} ({:#x})", e.message(), e.code().0)
}

/// Windows' PDF engine runs on threads of their own, in the multithreaded apartment.
fn com_mta() {
    unsafe {
        let _ = windows::Win32::System::Com::CoInitializeEx(None, windows::Win32::System::Com::COINIT_MULTITHREADED);
    }
}

fn open(path: &Path) -> Result<PdfDocument, String> {
    com_mta();
    let file = StorageFile::GetFileFromPathAsync(&HSTRING::from(path.as_os_str())).and_then(|op| op.join()).map_err(err)?;
    PdfDocument::LoadFromFileAsync(&file).and_then(|op| op.join()).map_err(err)
}

/// The page sizes in DIPs (1/96 in), read on a thread of its own (Windows' PDF engine is
/// asynchronous and the window's thread must not wait on it).
fn read(path: &Path) -> Result<Doc, String> {
    std::thread::scope(|s| {
        s.spawn(|| {
            let doc = open(path)?;
            let n = doc.PageCount().map_err(err)?;
            let pages = (0..n)
                .map(|i| doc.GetPage(i).and_then(|p| p.Size()).map(|s| (s.Width, s.Height)).map_err(err))
                .collect::<Result<Vec<_>, _>>()?;
            Ok(Doc { pages })
        })
        .join()
        .map_err(|_| "the PDF reader stopped".to_string())?
    })
}

/// The DEVMODE paper code for a page of `w` x `h` mm (either way round), when it is one of the
/// papers Print Sketch lays out.
fn paper_code(w: f64, h: f64) -> Option<i16> {
    let (a, b) = if w < h { (w, h) } else { (h, w) };
    [(215.9, 279.4, 1), (215.9, 355.6, 5), (279.4, 431.8, 3), (210.0, 297.0, 9), (297.0, 420.0, 8)]
        .into_iter()
        .find(|(pw, ph, _)| (a - pw).abs() < 2.0 && (b - ph).abs() < 2.0)
        .map(|(_, _, c)| c)
}

fn mm(dip: f32) -> f64 {
    dip as f64 / 96.0 * 25.4
}

/// Brings the dialog's owner to the front, though the helper is a background process: the
/// click that sent the print was in SolidCraft, which holds the foreground.
fn come_forward(owner: HWND) {
    unsafe {
        let fg = GetForegroundWindow();
        let theirs = GetWindowThreadProcessId(fg, None);
        let mine = GetCurrentThreadId();
        let attached = theirs != 0 && theirs != mine && AttachThreadInput(mine, theirs, true).as_bool();
        let _ = SetWindowPos(owner, Some(HWND_TOPMOST), 0, 0, 1, 1, SWP_SHOWWINDOW | SWP_NOACTIVATE);
        let _ = SetForegroundWindow(owner);
        if attached {
            let _ = AttachThreadInput(mine, theirs, false);
        }
    }
}

/// The print dialog's hook: brings the dialog to the front when it opens (the helper runs in the
/// background), and otherwise leaves the dialog to its usual handling.
unsafe extern "system" fn print_hook(dlg: HWND, msg: u32, _wp: WPARAM, _lp: LPARAM) -> usize {
    if msg == WM_INITDIALOG {
        let _ = SetWindowPos(dlg, Some(HWND_TOPMOST), 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE);
        let _ = SetForegroundWindow(dlg);
        let _ = BringWindowToTop(dlg);
        // Front once; not kept above everything else after that.
        let _ = SetWindowPos(dlg, Some(HWND_NOTOPMOST), 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE);
        return 1;
    }
    0
}

fn hide(owner: HWND) {
    unsafe {
        let _ = ShowWindow(owner, SW_HIDE);
    }
}

pub fn print_pdf(owner: HWND, path: &Path) -> Result<Outcome, String> {
    let doc = read(path)?;
    let count = doc.pages.len();
    if count == 0 {
        return Err("the PDF has no pages".into());
    }
    let (w0, h0) = doc.pages[0];
    let name = path.file_stem().map(|n| n.to_string_lossy().into_owned()).unwrap_or_else(|| "Sketch".into());

    // The default printer's settings, turned to the PDF's paper and orientation.
    let mut pd = PRINTDLGW { lStructSize: std::mem::size_of::<PRINTDLGW>() as u32, Flags: PD_RETURNDEFAULT, ..Default::default() };
    unsafe {
        if PrintDlgW(&mut pd).as_bool() && !pd.hDevMode.is_invalid() {
            let dm = GlobalLock(pd.hDevMode) as *mut DEVMODEW;
            if !dm.is_null() {
                let d = &mut *dm;
                d.Anonymous1.Anonymous1.dmOrientation = if w0 > h0 { 2 } else { 1 };
                d.dmFields |= DM_ORIENTATION;
                if let Some(code) = paper_code(mm(w0), mm(h0)) {
                    d.Anonymous1.Anonymous1.dmPaperSize = code;
                    d.dmFields |= DM_PAPERSIZE;
                }
                let _ = GlobalUnlock(pd.hDevMode);
            }
        }
    }
    // The hook makes Windows show the classic print dialog: Windows 11's new one, shown without a
    // hook, closes on Print but never returns to a helper like this one (seen 12-10 on 24H2).
    pd.Flags = PD_RETURNDC
        | PD_USEDEVMODECOPIESANDCOLLATE
        | PD_NOSELECTION
        | PD_ENABLEPRINTHOOK
        | if count > 1 { PRINTDLGEX_FLAGS(0) } else { PD_NOPAGENUMS };
    pd.lpfnPrintHook = Some(print_hook);
    pd.hwndOwner = owner;
    pd.nMinPage = 1;
    pd.nMaxPage = count as u16;
    pd.nFromPage = 1;
    pd.nToPage = count as u16;
    crate::log(&format!("dialog for {count} page(s), {:.0} x {:.0} mm", mm(w0), mm(h0)));
    come_forward(owner);
    let ok = unsafe { PrintDlgW(&mut pd).as_bool() };
    hide(owner);
    crate::log(&format!("dialog closed: {}", if ok { "Print" } else { "cancelled or failed" }));
    let free = |pd: &PRINTDLGW| unsafe {
        if !pd.hDevMode.is_invalid() {
            let _ = GlobalFree(Some(pd.hDevMode));
        }
        if !pd.hDevNames.is_invalid() {
            let _ = GlobalFree(Some(pd.hDevNames));
        }
    };
    if !ok {
        let code = unsafe { CommDlgExtendedError() };
        free(&pd);
        return if code.0 == 0 { Ok(Outcome::Cancelled) } else { Err(format!("the print dialog failed (error {:#x})", code.0)) };
    }
    let hdc = pd.hDC;
    let (first, last) = if pd.Flags.contains(PD_PAGENUMS) {
        (pd.nFromPage.max(1) as usize, (pd.nToPage as usize).min(count))
    } else {
        (1, count)
    };
    free(&pd);
    let result = print_pages(owner, hdc, path, &doc, first, last, &name, None);
    unsafe {
        let _ = DeleteDC(hdc);
    }
    result
}

#[allow(clippy::too_many_arguments)]
fn print_pages(
    owner: HWND,
    hdc: HDC,
    path: &Path,
    doc: &Doc,
    first: usize,
    last: usize,
    name: &str,
    output: Option<&str>,
) -> Result<Outcome, String> {
    let caps = |i| unsafe { GetDeviceCaps(Some(hdc), i) };
    let (dpx, dpy) = (caps(LOGPIXELSX) as f64, caps(LOGPIXELSY) as f64);
    let (paper_w, paper_h) = (caps(PHYSICALWIDTH), caps(PHYSICALHEIGHT));
    let (off_x, off_y) = (caps(PHYSICALOFFSETX), caps(PHYSICALOFFSETY));
    crate::log(&format!("printer: {dpx} x {dpy} dpi, paper {paper_w} x {paper_h} dots, offset {off_x}, {off_y}; pages {first} to {last}"));
    if dpx <= 0.0 || dpy <= 0.0 {
        return Err("the printer gave no resolution".into());
    }
    // A page larger than the printer's paper would lose its edges: say so first.
    let (w0, h0) = doc.pages[first - 1];
    let need = ((w0 as f64 / 96.0 * dpx) as i32, (h0 as f64 / 96.0 * dpy) as i32);
    let slack = (2.0 / 25.4 * dpx) as i32;
    if need.0 > paper_w + slack || need.1 > paper_h + slack {
        let text = format!(
            "The sketch's pages are {:.0} x {:.0} mm but the printer's paper is {:.0} x {:.0} mm, so their edges would be cut off.\n\nPrint anyway? (No: choose the right paper or orientation and print again from SolidCraft.)",
            mm(w0),
            mm(h0),
            paper_w as f64 / dpx * 25.4,
            paper_h as f64 / dpy * 25.4
        );
        if message(owner, &text, MB_YESNO | MB_ICONWARNING) != IDYES {
            return Ok(Outcome::Cancelled);
        }
    }
    let doc_name = wide(name);
    let out = output.map(wide);
    let di = DOCINFOW {
        cbSize: std::mem::size_of::<DOCINFOW>() as i32,
        lpszDocName: PCWSTR(doc_name.as_ptr()),
        lpszOutput: out.as_ref().map(|o| PCWSTR(o.as_ptr())).unwrap_or(PCWSTR::null()),
        ..Default::default()
    };
    crate::log("starting the job");
    if unsafe { StartDocW(hdc, &di) } <= 0 {
        return Err("the printer would not start the job".into());
    }
    // The device context is used by the rendering thread only while this thread waits for it.
    let dc = hdc.0 as usize;
    let printed = std::thread::scope(|s| {
        s.spawn(move || -> Result<usize, String> {
            let hdc = HDC(dc as *mut core::ffi::c_void);
            let pdf = open(path)?;
            for i in first..=last {
                let page = pdf.GetPage((i - 1) as u32).map_err(err)?;
                crate::log(&format!("page {i}"));
                if unsafe { StartPage(hdc) } <= 0 {
                    return Err(format!("the printer would not start page {i}"));
                }
                page_out(hdc, &page, dpx, dpy, (paper_w, paper_h), (off_x, off_y))?;
                if unsafe { EndPage(hdc) } <= 0 {
                    return Err(format!("the printer would not finish page {i}"));
                }
            }
            Ok(last + 1 - first)
        })
        .join()
        .map_err(|_| "the printing thread stopped".to_string())?
    });
    match printed {
        Ok(n) => {
            crate::log("ending the job");
            if unsafe { EndDoc(hdc) } <= 0 {
                return Err("the printer would not finish the job".into());
            }
            Ok(Outcome::Printed(n))
        }
        Err(e) => {
            unsafe {
                let _ = windows::Win32::Storage::Xps::AbortDoc(hdc);
            }
            Err(e)
        }
    }
}

/// One page, at the printer's resolution, centred on its paper.
fn page_out(hdc: HDC, page: &PdfPage, dpx: f64, dpy: f64, paper: (i32, i32), off: (i32, i32)) -> Result<(), String> {
    let size = page.Size().map_err(err)?;
    let w = (size.Width as f64 / 96.0 * dpx).round() as u32;
    let h = (size.Height as f64 / 96.0 * dpy).round() as u32;
    // Where the page's top left goes on the printable area, the page centred on the paper.
    let x0 = (paper.0 - w as i32) / 2 - off.0;
    let y0 = (paper.1 - h as i32) / 2 - off.1;
    let mut row = 0u32;
    while row < h {
        let rows = BAND.min(h - row);
        let opts = PdfPageRenderOptions::new().map_err(err)?;
        let top = row as f64 / h as f64 * size.Height as f64;
        let tall = rows as f64 / h as f64 * size.Height as f64;
        opts.SetSourceRect(Rect { X: 0.0, Y: top as f32, Width: size.Width, Height: tall as f32 }).map_err(err)?;
        opts.SetDestinationWidth(w).map_err(err)?;
        opts.SetDestinationHeight(rows).map_err(err)?;
        opts.SetBitmapEncoderId(BitmapEncoder::BmpEncoderId().map_err(err)?).map_err(err)?;
        let stream = InMemoryRandomAccessStream::new().map_err(err)?;
        page.RenderWithOptionsToStreamAsync(&stream, &opts).and_then(|op| op.join()).map_err(err)?;
        stream.Seek(0).map_err(err)?;
        let dec = BitmapDecoder::CreateAsync(&stream).and_then(|op| op.join()).map_err(err)?;
        let (bw, bh) = (dec.PixelWidth().map_err(err)?, dec.PixelHeight().map_err(err)?);
        let px = dec
            .GetPixelDataTransformedAsync(
                BitmapPixelFormat::Bgra8,
                BitmapAlphaMode::Ignore,
                &BitmapTransform::new().map_err(err)?,
                ExifOrientationMode::IgnoreExifOrientation,
                ColorManagementMode::DoNotColorManage,
            )
            .and_then(|op| op.join())
            .map_err(err)?;
        let data = px.DetachPixelData().map_err(err)?;
        let bmi = BITMAPINFO {
            bmiHeader: BITMAPINFOHEADER {
                biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
                biWidth: bw as i32,
                biHeight: -(bh as i32),
                biPlanes: 1,
                biBitCount: 32,
                biCompression: BI_RGB.0,
                ..Default::default()
            },
            ..Default::default()
        };
        let done = unsafe {
            StretchDIBits(
                hdc,
                x0,
                y0 + row as i32,
                w as i32,
                rows as i32,
                0,
                0,
                bw as i32,
                bh as i32,
                Some(data.as_ptr() as *const core::ffi::c_void),
                &bmi,
                DIB_RGB_COLORS,
                SRCCOPY,
            )
        };
        if done == 0 {
            return Err("the printer would not take a page's picture".into());
        }
        row += rows;
    }
    Ok(())
}

/// For testing without paper: every page to the printer named, with its default settings and no
/// dialog, into `output` when the printer writes a file (Microsoft Print to PDF).
pub fn print_to(printer: &str, path: &Path, output: Option<&str>) -> Result<Outcome, String> {
    let doc = read(path)?;
    let p = wide(printer);
    let hdc = unsafe { CreateDCW(windows::core::w!("WINSPOOL"), PCWSTR(p.as_ptr()), PCWSTR::null(), None) };
    if hdc.is_invalid() {
        return Err(format!("no printer named {printer}"));
    }
    let r = print_pages(HWND::default(), hdc, path, &doc, 1, doc.pages.len(), "Sketch Print test", output);
    unsafe {
        let _ = DeleteDC(hdc);
    }
    r
}
