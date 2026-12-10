//! SolidCraft Print Helper. SolidCraft plugins cannot reach a printer, so the Print Sketch plugin
//! writes its PDF into `%TEMP%\SolidCraft Print`; this helper, started at logon, sits in the tray,
//! sees each new PDF, shows the Windows print dialog (set to the PDF's paper and orientation),
//! prints it at actual size and deletes it, printed or cancelled.

#![windows_subsystem = "windows"]

mod print;
mod setup;

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

use windows::core::{w, PCWSTR};
use windows::Win32::Foundation::*;
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::Threading::CreateMutexW;
use windows::Win32::UI::Shell::*;
use windows::Win32::UI::WindowsAndMessaging::*;

const WM_TRAY: u32 = WM_APP + 1;
const TIMER: usize = 1;
/// Trying the SolidCraft setup again, while it has not succeeded.
const SETUP_TIMER: usize = 2;
const MENU_OPEN: usize = 10;
const MENU_QUIT: usize = 11;
/// A PDF older than this when the helper starts was meant for an earlier session: deleted, not printed.
const STALE: Duration = Duration::from_secs(120);

pub fn folder() -> PathBuf {
    let temp = std::env::var_os("TEMP").map(PathBuf::from).unwrap_or_else(std::env::temp_dir);
    temp.join("SolidCraft Print")
}

pub fn log(msg: &str) {
    use std::io::Write;
    let Some(dir) = std::env::var_os("LOCALAPPDATA").map(|d| PathBuf::from(d).join("SolidCraft Print Helper")) else { return };
    let _ = std::fs::create_dir_all(&dir);
    let path = dir.join("helper.log");
    // Keep the log short: start again past 1 MB.
    if std::fs::metadata(&path).map(|m| m.len() > 1 << 20).unwrap_or(false) {
        let _ = std::fs::remove_file(&path);
    }
    if let Ok(mut f) = std::fs::OpenOptions::new().create(true).append(true).open(path) {
        let secs = SystemTime::now().duration_since(SystemTime::UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0);
        let _ = writeln!(f, "{secs} {msg}");
    }
}

pub fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

struct State {
    /// PDFs seen, with the size they had last time: one is printed once its size holds still.
    seen: HashMap<PathBuf, u64>,
    busy: bool,
}

static mut STATE: Option<State> = None;

#[allow(static_mut_refs)]
fn state() -> &'static mut State {
    unsafe { STATE.get_or_insert_with(|| State { seen: HashMap::new(), busy: false }) }
}

fn pdfs(dir: &Path) -> Vec<(PathBuf, u64, SystemTime)> {
    let Ok(rd) = std::fs::read_dir(dir) else { return Vec::new() };
    let mut v: Vec<_> = rd
        .flatten()
        .filter(|e| e.path().extension().map(|x| x.eq_ignore_ascii_case("pdf")).unwrap_or(false))
        .filter_map(|e| {
            let m = e.metadata().ok()?;
            m.is_file().then(|| (e.path(), m.len(), m.modified().unwrap_or(SystemTime::UNIX_EPOCH)))
        })
        .collect();
    v.sort_by_key(|(_, _, t)| *t);
    v
}

/// Whether nothing else has the file open (the app publishes it whole, but be sure).
fn ready(p: &Path) -> bool {
    use std::os::windows::fs::OpenOptionsExt;
    std::fs::OpenOptions::new().read(true).share_mode(0).open(p).is_ok()
}

fn tick(hwnd: HWND) {
    let st = state();
    if st.busy {
        return;
    }
    let dir = folder();
    let _ = std::fs::create_dir_all(&dir);
    let now = pdfs(&dir);
    st.seen.retain(|p, _| now.iter().any(|(q, _, _)| q == p));
    for (path, len, _) in now {
        let prev = st.seen.insert(path.clone(), len);
        if prev == Some(len) && len > 0 && ready(&path) {
            st.busy = true;
            st.seen.remove(&path);
            let name = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
            log(&format!("printing {name}"));
            match print::print_pdf(hwnd, &path) {
                Ok(print::Outcome::Printed(pages)) => log(&format!("printed {name}: {pages} page(s)")),
                Ok(print::Outcome::Cancelled) => log(&format!("cancelled {name}")),
                Err(e) => {
                    log(&format!("failed {name}: {e}"));
                    message(hwnd, &format!("Could not print {name}:\n\n{e}"), MB_ICONWARNING);
                }
            }
            if let Err(e) = std::fs::remove_file(&path) {
                log(&format!("could not delete {name}: {e}"));
            }
            st.busy = false;
            // One at a time: the next waits for the next tick.
            break;
        }
    }
}

pub fn message(hwnd: HWND, text: &str, icon: MESSAGEBOX_STYLE) -> MESSAGEBOX_RESULT {
    let t = wide(text);
    unsafe { MessageBoxW(Some(hwnd), PCWSTR(t.as_ptr()), w!("SolidCraft Print Helper"), icon | MB_SETFOREGROUND | MB_TOPMOST) }
}

fn tray(hwnd: HWND, add: bool) {
    let mut nid = NOTIFYICONDATAW {
        cbSize: std::mem::size_of::<NOTIFYICONDATAW>() as u32,
        hWnd: hwnd,
        uID: 1,
        uFlags: NIF_ICON | NIF_MESSAGE | NIF_TIP,
        uCallbackMessage: WM_TRAY,
        hIcon: unsafe { LoadIconW(None, IDI_APPLICATION).unwrap_or_default() },
        ..Default::default()
    };
    let tip = wide("SolidCraft Print Helper: prints sketches sent by Print Sketch");
    for (d, s) in nid.szTip.iter_mut().zip(tip.iter()) {
        *d = *s;
    }
    unsafe {
        let _ = Shell_NotifyIconW(if add { NIM_ADD } else { NIM_DELETE }, &nid);
    }
}

fn balloon(hwnd: HWND, title: &str, text: &str) {
    let mut nid = NOTIFYICONDATAW {
        cbSize: std::mem::size_of::<NOTIFYICONDATAW>() as u32,
        hWnd: hwnd,
        uID: 1,
        uFlags: NIF_INFO,
        dwInfoFlags: NIIF_INFO,
        ..Default::default()
    };
    for (d, s) in nid.szInfoTitle.iter_mut().zip(wide(title).iter()) {
        *d = *s;
    }
    for (d, s) in nid.szInfo.iter_mut().zip(wide(text).iter()) {
        *d = *s;
    }
    unsafe {
        let _ = Shell_NotifyIconW(NIM_MODIFY, &nid);
    }
}

fn menu(hwnd: HWND) {
    unsafe {
        let Ok(m) = CreatePopupMenu() else { return };
        let _ = AppendMenuW(m, MF_STRING, MENU_OPEN, w!("Open the print folder"));
        let _ = AppendMenuW(m, MF_SEPARATOR, 0, None);
        let _ = AppendMenuW(m, MF_STRING, MENU_QUIT, w!("Quit"));
        let mut pt = POINT::default();
        let _ = GetCursorPos(&mut pt);
        let _ = SetForegroundWindow(hwnd);
        let _ = TrackPopupMenu(m, TPM_RIGHTBUTTON, pt.x, pt.y, Some(0), hwnd, None);
        let _ = DestroyMenu(m);
    }
}

extern "system" fn wndproc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    match msg {
        WM_TIMER => {
            if wp.0 == SETUP_TIMER {
                setup_now(hwnd, false);
            } else {
                tick(hwnd);
            }
            LRESULT(0)
        }
        WM_TRAY => {
            let ev = (lp.0 & 0xffff) as u32;
            if ev == WM_RBUTTONUP || ev == WM_CONTEXTMENU {
                menu(hwnd);
            } else if ev == WM_LBUTTONDBLCLK {
                open_folder();
            }
            LRESULT(0)
        }
        WM_COMMAND => {
            match wp.0 & 0xffff {
                MENU_OPEN => open_folder(),
                MENU_QUIT => unsafe {
                    let _ = DestroyWindow(hwnd);
                },
                _ => {}
            }
            LRESULT(0)
        }
        WM_DESTROY => {
            tray(hwnd, false);
            unsafe { PostQuitMessage(0) };
            LRESULT(0)
        }
        _ => unsafe { DefWindowProcW(hwnd, msg, wp, lp) },
    }
}

/// Sets SolidCraft up (plugins and folder grant). `first`: the helper just started, so a problem
/// is shown; later tries (every few minutes while one stands) stay quiet until they succeed.
fn setup_now(hwnd: HWND, first: bool) {
    let done = setup::ensure_plugins();
    if done.changed.iter().any(|c| !c.starts_with("removed")) {
        balloon(hwnd, "Print Sketch is ready in SolidCraft", "Sketch tab > Print sketch. If SolidCraft is open, restart it to see the button.");
    }
    unsafe {
        match done.problem {
            Some(p) => {
                SetTimer(Some(hwnd), SETUP_TIMER, 5 * 60 * 1000, None);
                if first {
                    message(hwnd, &p, MB_ICONWARNING);
                }
            }
            None => {
                let _ = KillTimer(Some(hwnd), SETUP_TIMER);
            }
        }
    }
}

fn open_folder() {
    let dir = folder();
    let _ = std::fs::create_dir_all(&dir);
    let d = wide(&dir.to_string_lossy());
    unsafe {
        ShellExecuteW(None, w!("open"), PCWSTR(d.as_ptr()), None, None, SW_SHOWNORMAL);
    }
}

fn main() {
    // Test switch, for printing without the dialog: --print-to <printer> <pdf> [output file].
    let args: Vec<String> = std::env::args().collect();
    // The uninstaller: take the plugins out of SolidCraft.
    if args.get(1).map(String::as_str) == Some("--remove-plugins") {
        setup::remove_plugins();
        return;
    }
    // Set up the plugins and stop (for testing, and for an installer that wants to wait for it).
    if args.get(1).map(String::as_str) == Some("--setup") {
        let done = setup::ensure_plugins();
        log(&format!(
            "--setup: {}{}",
            if done.changed.is_empty() { "nothing to do".to_string() } else { done.changed.join(", ") },
            done.problem.map(|p| format!("; problem: {p}")).unwrap_or_default()
        ));
        return;
    }
    if args.get(1).map(String::as_str) == Some("--print-to") && args.len() >= 4 {
        let r = print::print_to(&args[2], Path::new(&args[3]), args.get(4).map(String::as_str));
        log(&format!("--print-to {}: {}", args[2], match r { Ok(print::Outcome::Printed(n)) => format!("printed {n} page(s)"), Ok(print::Outcome::Cancelled) => "cancelled".into(), Err(e) => e }));
        return;
    }
    // One helper per user session.
    let _mutex = unsafe { CreateMutexW(None, true, w!("Local\\SolidCraftPrintHelper")) };
    if unsafe { GetLastError() } == ERROR_ALREADY_EXISTS {
        return;
    }
    let dir = folder();
    if let Err(e) = std::fs::create_dir_all(&dir) {
        log(&format!("cannot make {}: {e}", dir.display()));
    }
    // Left over from before: old ones are dropped, recent ones (sent just before the helper
    // started) are printed.
    for (p, _, t) in pdfs(&dir) {
        if SystemTime::now().duration_since(t).unwrap_or_default() > STALE {
            log(&format!("dropping old {}", p.display()));
            let _ = std::fs::remove_file(p);
        }
    }
    log(&format!("started, watching {}", dir.display()));
    // The window's thread is a single-threaded COM apartment: Windows 11's print dialog (XAML,
    // PrintExperience) answers through COM and never returns to a thread that is not one.
    unsafe {
        let _ = windows::Win32::System::Com::CoInitializeEx(None, windows::Win32::System::Com::COINIT_APARTMENTTHREADED);
    }
    unsafe {
        let inst = GetModuleHandleW(None).unwrap_or_default();
        let class = w!("SolidCraftPrintHelper");
        let wc = WNDCLASSW { lpfnWndProc: Some(wndproc), hInstance: inst.into(), lpszClassName: class, ..Default::default() };
        RegisterClassW(&wc);
        let Ok(hwnd) = CreateWindowExW(
            WS_EX_TOOLWINDOW,
            class,
            w!("SolidCraft Print Helper"),
            WS_POPUP,
            0,
            0,
            0,
            0,
            None,
            None,
            Some(inst.into()),
            None,
        ) else {
            log("cannot make the helper's window");
            return;
        };
        tray(hwnd, true);
        SetTimer(Some(hwnd), TIMER, 500, None);
        // Make sure SolidCraft has the plugins, with Print Sketch's folder granted; say so when it
        // can't, and keep trying.
        setup_now(hwnd, true);
        let mut msg = MSG::default();
        while GetMessageW(&mut msg, None, 0, 0).as_bool() {
            let _ = TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
    }
    log("quit");
}
