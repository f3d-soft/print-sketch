//! Puts the two SolidCraft plugins that come with the helper (in its `plugins` folder) into
//! SolidCraft, with nothing for the user to choose: Print Sketch with its folder grant set to the
//! folder this helper watches, Sketch Print as it is. It uses SolidCraft's own command line
//! (`plugin.install` with an `approve` object, approvals kept in the grant store the desktop app
//! reads), and does nothing when the installed plugins are already these versions with that grant.

use std::path::{Path, PathBuf};
use std::process::Command;

use crate::{folder, log};

/// Plugins earlier versions put into SolidCraft and this one takes out again: Sketch Print, the
/// PDF exporter, dropped from 0.3.1 so that Print Sketch is the one button.
const RETIRED: &[&str] = &["sketch-print"];

/// The plugin whose folder grant is the print folder, and the grant's name in its manifest.
const PRINT_PLUGIN: &str = "print-sketch";
const PRINT_GRANT: &str = "print";

/// SolidCraft's command line: in Program Files, a per-user install, wherever the app's App Paths
/// entry (machine or user) puts solidcraft.exe, or on the PATH.
fn cli() -> Option<PathBuf> {
    let mut places = vec![PathBuf::from(r"C:\Program Files\SolidCraft\solidcraft-cli.exe")];
    if let Some(pf) = std::env::var_os("ProgramFiles") {
        places.push(PathBuf::from(pf).join("SolidCraft").join("solidcraft-cli.exe"));
    }
    if let Some(la) = std::env::var_os("LOCALAPPDATA") {
        places.push(PathBuf::from(&la).join("Programs").join("SolidCraft").join("solidcraft-cli.exe"));
        places.push(PathBuf::from(&la).join("SolidCraft").join("solidcraft-cli.exe"));
    }
    if let Some(c) = places.into_iter().find(|p| p.is_file()) {
        return Some(c);
    }
    for hive in ["HKLM", "HKCU"] {
        let key = format!(r"{hive}\SOFTWARE\Microsoft\Windows\CurrentVersion\App Paths\solidcraft.exe");
        if let Ok(out) = quiet(Command::new("reg").args(["query", &key, "/ve"])) {
            if let Some(exe) = out.lines().find(|l| l.contains("REG_SZ")).and_then(|l| l.split("REG_SZ").nth(1)) {
                let c = Path::new(exe.trim().trim_matches('"')).parent().map(|d| d.join("solidcraft-cli.exe"));
                if let Some(c) = c.filter(|c| c.is_file()) {
                    return Some(c);
                }
            }
        }
    }
    let out = quiet(Command::new("where").arg("solidcraft-cli.exe")).ok()?;
    out.lines().map(|l| PathBuf::from(l.trim())).find(|p| p.is_file())
}

/// Runs a command with no console window; its standard output.
fn quiet(cmd: &mut Command) -> Result<String, String> {
    use std::os::windows::process::CommandExt;
    const CREATE_NO_WINDOW: u32 = 0x0800_0000;
    let out = cmd.creation_flags(CREATE_NO_WINDOW).output().map_err(|e| e.to_string())?;
    let text = String::from_utf8_lossy(&out.stdout).into_owned();
    if out.status.success() {
        Ok(text)
    } else {
        Err(format!("{}{}", text.trim(), String::from_utf8_lossy(&out.stderr).trim()))
    }
}

/// A plugins folder other than the desktop app's, for testing (`SCPRINT_PLUGINS_DIR`).
fn test_dir() -> Option<PathBuf> {
    std::env::var_os("SCPRINT_PLUGINS_DIR").map(PathBuf::from)
}

fn run(cli: &Path, command: &str, params: &serde_json::Value) -> Result<serde_json::Value, String> {
    let mut c = Command::new(cli);
    c.args(["exec", "--keep-plugin-approvals"]);
    if let Some(d) = test_dir() {
        c.arg("--plugins-dir").arg(d);
    }
    let text = quiet(c.args([command, &params.to_string()]))?;
    serde_json::from_str(&text).map_err(|e| format!("{command} gave {e}: {}", text.chars().take(300).collect::<String>()))
}

fn plugins_dir() -> Option<PathBuf> {
    if let Some(d) = test_dir() {
        return Some(d);
    }
    std::env::var_os("LOCALAPPDATA").map(|d| PathBuf::from(d).join("SolidCraft").join("plugins"))
}

fn installed_version(id: &str) -> Option<String> {
    let text = std::fs::read_to_string(plugins_dir()?.join(id).join("plugin.json")).ok()?;
    let v: serde_json::Value = serde_json::from_str(&text).ok()?;
    v["version"].as_str().map(String::from)
}

/// Whether the stored approval grants the print folder for writing.
fn grant_ok(id: &str, dir: &Path) -> bool {
    let Some(text) = plugins_dir().and_then(|p| std::fs::read_to_string(p.join(".grants").join(format!("{id}.json"))).ok()) else {
        return false;
    };
    let Ok(v) = serde_json::from_str::<serde_json::Value>(&text) else { return false };
    let want = dir.to_string_lossy().to_lowercase();
    v["folders"].as_array().is_some_and(|f| {
        f.iter().any(|g| {
            g["name"] == PRINT_GRANT
                && g["write"] == true
                && g["folder"].as_str().is_some_and(|p| p.trim_end_matches('\\').to_lowercase() == want.trim_end_matches('\\'))
        })
    })
}

/// The bundled plugin zips: (id, version, path), from names like `print-sketch-0.1.0.zip`.
fn bundled() -> Vec<(String, String, PathBuf)> {
    let Some(dir) = std::env::current_exe().ok().and_then(|e| e.parent().map(|p| p.join("plugins"))) else { return Vec::new() };
    let Ok(rd) = std::fs::read_dir(dir) else { return Vec::new() };
    rd.flatten()
        .filter_map(|e| {
            let p = e.path();
            let stem = p.file_stem()?.to_string_lossy().into_owned();
            if !p.extension()?.eq_ignore_ascii_case("zip") {
                return None;
            }
            let (id, version) = stem.rsplit_once('-')?;
            Some((id.to_string(), version.to_string(), p))
        })
        .fold(Vec::<(String, String, PathBuf)>::new(), |mut v, z| {
            // The newest version of each plugin only.
            match v.iter_mut().find(|(id, _, _)| *id == z.0) {
                Some(have) if newer(&z.1, &have.1) => *have = z,
                Some(_) => {}
                None => v.push(z),
            }
            v
        })
}

fn newer(a: &str, b: &str) -> bool {
    let parts = |s: &str| s.split('.').map(|p| p.parse::<u64>().unwrap_or(0)).collect::<Vec<_>>();
    parts(a) > parts(b)
}

/// What a setup did: what it changed, and what kept it from finishing, in the user's words.
#[derive(Default)]
pub struct Setup {
    pub changed: Vec<String>,
    pub problem: Option<String>,
}

/// Installs or updates the bundled plugins where needed.
pub fn ensure_plugins() -> Setup {
    let mut out = Setup::default();
    let zips = bundled();
    if zips.is_empty() {
        out.problem = Some("The Print Sketch plugin is missing from the helper's folder. Install Print Sketch for SolidCraft again.".into());
        log("setup: no plugin zips beside the helper");
        return out;
    }
    let Some(cli) = cli() else {
        log("setup: SolidCraft is not installed (no solidcraft-cli.exe); the plugins wait for it");
        out.problem = Some(
            "SolidCraft wasn't found on this PC, so Print Sketch could not be added to it.\n\nInstall SolidCraft 0.60 or newer. The helper tries again every few minutes, and at every logon.".into(),
        );
        return out;
    };
    let dir = folder();
    let _ = std::fs::create_dir_all(&dir);
    for id in RETIRED {
        if installed_version(id).is_some() {
            match run(&cli, "plugin.remove", &serde_json::json!({"id": id})) {
                Ok(_) => {
                    log(&format!("setup: removed {id}, which this version no longer ships"));
                    out.changed.push(format!("removed {id}"));
                }
                Err(e) => log(&format!("setup: could not remove {id}: {e}")),
            }
        }
    }
    for (id, version, zip) in zips {
        let wants_folder = id == PRINT_PLUGIN;
        let have = installed_version(&id);
        if have.as_deref() == Some(version.as_str()) && (!wants_folder || grant_ok(&id, &dir)) {
            continue;
        }
        let approve = if wants_folder {
            serde_json::json!({"folders": [{"name": PRINT_GRANT, "path": dir.to_string_lossy(), "read": false, "write": true}]})
        } else {
            serde_json::json!({})
        };
        let path = zip.to_string_lossy().replace('\\', "/");
        let result = run(&cli, "plugin.install", &serde_json::json!({"path": path, "dry_run": true, "approve": approve})).and_then(|dry| {
            let approval = dry["approval"].as_str().ok_or("the dry run gave no approval hash")?;
            let archive = dry["archive"].as_str().ok_or("the dry run gave no archive hash")?;
            run(
                &cli,
                "plugin.install",
                &serde_json::json!({"path": path, "approval": approval, "archive": archive, "approve": approve, "replace": have.is_some()}),
            )
        });
        match result {
            Ok(_) => {
                log(&format!("setup: installed {id} {version} (was {})", have.as_deref().unwrap_or("not installed")));
                out.changed.push(format!("{id} {version}"));
            }
            Err(e) => {
                log(&format!("setup: could not install {id} {version}: {e}"));
                out.problem = Some(format!(
                    "Print Sketch could not be added to SolidCraft:\n\n{}\n\nThis needs SolidCraft 0.60 or newer. The helper tries again every few minutes, and at every logon.",
                    e.chars().take(400).collect::<String>()
                ));
            }
        }
    }
    out
}

/// Takes the bundled plugins out of SolidCraft (the uninstaller runs this).
pub fn remove_plugins() {
    let Some(cli) = cli() else { return };
    let ids: Vec<String> = bundled().into_iter().map(|(id, _, _)| id).chain(RETIRED.iter().map(|s| s.to_string())).collect();
    for id in ids {
        if installed_version(&id).is_none() {
            continue;
        }
        match run(&cli, "plugin.remove", &serde_json::json!({"id": id})) {
            Ok(_) => log(&format!("removed {id}")),
            Err(e) => log(&format!("could not remove {id}: {e}")),
        }
    }
}
