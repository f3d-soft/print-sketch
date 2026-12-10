//! Two SolidCraft plugins from one crate, both laying out one sketch at actual size as a PDF:
//! - Sketch Print, an exporter (File > Export), the default build;
//! - Print Sketch (`--features print`), a command (Sketch ribbon, File menu) that writes the PDF
//!   into the folder the user granted, where the SolidCraft Print Helper prints it and deletes it.
//! A plugin cannot reach a printer itself: it runs only SolidCraft's commands.

pub mod curves;
pub mod pdf;
pub mod svg;

use serde_json::{json, Value};

#[cfg(all(target_arch = "wasm32", feature = "print"))]
mod host {
    wit_bindgen::generate!({ path: "wit", world: "print-plugin" });

    use craft::plugin::types::{FieldFailure, PluginError};
    use craft::plugin::{clock, commands, files};
    use exports::craft::plugin::entry::Guest;

    struct Plugin;

    fn run(cmd: &str, args: &serde_json::Value) -> Result<serde_json::Value, String> {
        match commands::run(cmd, &args.to_string()) {
            Ok(s) => serde_json::from_str(&s).map_err(|e| format!("{cmd} replied with something unreadable: {e}")),
            Err(PluginError::CommandFailed(f)) => Err(format!("{}: {}", f.command, f.reason)),
            Err(e) => Err(format!("{cmd}: {e:?}")),
        }
    }

    impl Guest for Plugin {
        fn execute(entry: String, params: String) -> Result<String, PluginError> {
            if entry != "print" {
                return Err(PluginError::Unsupported(format!("no entry named {entry}")));
            }
            let options: serde_json::Value = serde_json::from_str(&params).unwrap_or_default();
            let job = super::print_job(&options, &mut |c, a| run(c, a)).map_err(|e| match e {
                super::Error::Input(field, reason) => PluginError::InvalidInput(FieldFailure { field, reason }),
                super::Error::Unsupported(s) => PluginError::Unsupported(s),
            })?;
            // A name of its own for each print, so two prints never meet in the folder.
            let name = super::job_file_name(&job.sketch, clock::now());
            files::write_file(super::PRINT_GRANT, &name, &job.pdf)?;
            Ok(serde_json::json!({
                "sent": name,
                "sketch": job.sketch,
                "pages": job.pages,
                "note": "The SolidCraft Print Helper shows the print dialog and deletes the file once it has printed. If nothing happens, start the helper."
            })
            .to_string())
        }
    }

    export!(Plugin);
}

#[cfg(all(target_arch = "wasm32", not(feature = "print")))]
mod host {
    wit_bindgen::generate!({ path: "wit", world: "exporter-plugin" });

    use craft::plugin::commands;
    use craft::plugin::types::PluginError;
    use exports::craft::plugin::formats_provider::Guest;

    struct Plugin;

    fn run(cmd: &str, args: &serde_json::Value) -> Result<serde_json::Value, String> {
        match commands::run(cmd, &args.to_string()) {
            Ok(s) => serde_json::from_str(&s).map_err(|e| format!("{cmd} replied with something unreadable: {e}")),
            Err(PluginError::CommandFailed(f)) => Err(format!("{}: {}", f.command, f.reason)),
            Err(e) => Err(format!("{cmd}: {e:?}")),
        }
    }

    impl Guest for Plugin {
        fn export_file(slot: String, options: String) -> Result<Vec<u8>, PluginError> {
            if slot != "pdf" {
                return Err(PluginError::Unsupported(format!("no export slot named {slot}")));
            }
            let options: serde_json::Value = serde_json::from_str(&options).unwrap_or_default();
            super::export(&options, &mut |c, a| run(c, a)).map_err(|e| match e {
                super::Error::Input(field, reason) => PluginError::InvalidInput(craft::plugin::types::FieldFailure { field, reason }),
                super::Error::Unsupported(s) => PluginError::Unsupported(s),
            })
        }
    }

    export!(Plugin);
}

#[derive(Debug)]
pub enum Error {
    Input(String, String),
    Unsupported(String),
}

type Run<'a> = dyn FnMut(&str, &Value) -> Result<Value, String> + 'a;

fn name_of(v: &Value) -> Option<String> {
    match v {
        Value::String(s) if !s.is_empty() => Some(s.clone()),
        Value::Number(n) => Some(n.to_string()),
        Value::Object(o) => o.get("name").and_then(name_of).or_else(|| o.get("id").and_then(name_of)),
        _ => None,
    }
}

/// Which sketch to print: the one named, else the one being edited, else the only one shown.
fn choose(doc: &Value, asked: &str) -> Result<String, Error> {
    let sketches: Vec<&Value> = doc["sketches"].as_array().map(|a| a.iter().collect()).unwrap_or_default();
    let names: Vec<String> = sketches.iter().filter_map(|s| s["name"].as_str().map(String::from)).collect();
    if !asked.trim().is_empty() {
        let asked = asked.trim();
        return names
            .iter()
            .find(|n| n.as_str() == asked)
            .or_else(|| names.iter().find(|n| n.eq_ignore_ascii_case(asked)))
            .cloned()
            .ok_or_else(|| Error::Input("sketch".into(), format!("no sketch named \"{asked}\"; the sketches are: {}", names.join(", "))));
    }
    if let Some(active) = name_of(&doc["active_sketch"]) {
        // The active sketch may come as its id: give its name.
        return Ok(sketches
            .iter()
            .find(|s| s["id"].to_string() == active)
            .and_then(|s| s["name"].as_str().map(String::from))
            .unwrap_or(active));
    }
    if names.is_empty() {
        return Err(Error::Unsupported("the design has no sketch to print".into()));
    }
    let shown: Vec<&String> = sketches
        .iter()
        .zip(&names)
        .filter(|(s, _)| s["visible"].as_bool() != Some(false))
        .map(|(_, n)| n)
        .collect();
    match (names.len(), shown.len()) {
        (1, _) => Ok(names[0].clone()),
        (_, 1) => Ok(shown[0].clone()),
        _ => Err(Error::Input(
            "sketch".into(),
            format!("the design has several sketches: give the name of the one to print ({})", names.join(", ")),
        )),
    }
}

pub fn options(o: &Value) -> Result<pdf::Options, Error> {
    let paper_key = o["paper"].as_str().unwrap_or("letter");
    let (paper, paper_name) =
        pdf::paper(paper_key).ok_or_else(|| Error::Unsupported(format!("paper \"{paper_key}\" is not offered")))?;
    let orientation = match o["orientation"].as_str().unwrap_or("auto") {
        "portrait" => pdf::Orientation::Portrait,
        "landscape" => pdf::Orientation::Landscape,
        _ => pdf::Orientation::Auto,
    };
    let num = |k: &str, d: f64, lo: f64, hi: f64| -> Result<f64, Error> {
        let v = o[k].as_f64().unwrap_or(d);
        if v.is_finite() && (lo..=hi).contains(&v) {
            Ok(v)
        } else {
            Err(Error::Input(k.into(), format!("must be from {lo} to {hi}")))
        }
    };
    Ok(pdf::Options {
        paper,
        paper_name: paper_name.into(),
        orientation,
        margin: num("margin_mm", 10.0, 3.0, 30.0)?,
        overlap: num("overlap_mm", 15.0, 5.0, 50.0)?,
        line: num("line_mm", 0.2, 0.05, 1.0)?,
    })
}

/// The whole export, with the app's commands behind `run` (so it can be tried off the app).
pub fn export(o: &Value, run: &mut Run) -> Result<Vec<u8>, Error> {
    print_job(o, run).map(|j| j.pdf)
}

/// The folder grant Print Sketch writes into (its manifest's `runtime.permissions.files` name).
pub const PRINT_GRANT: &str = "print";

pub struct Job {
    pub sketch: String,
    pub pages: usize,
    pub pdf: Vec<u8>,
}

/// The PDF of the chosen sketch, with its name and page count.
pub fn print_job(o: &Value, run: &mut Run) -> Result<Job, Error> {
    let opts = options(o)?;
    let doc = run("document.inspect", &json!({})).map_err(Error::Unsupported)?;
    let sketch = choose(&doc, o["sketch"].as_str().unwrap_or(""))?;
    let inspect = run("sketch.inspect", &json!({"sketch": sketch})).map_err(Error::Unsupported)?;
    let drawing = curves::drawing(&inspect);
    let pages = pdf::layout(&drawing, &opts).map(|l| l.cols * l.rows).unwrap_or(0);
    let info = pdf::Info { design: doc["name"].as_str().unwrap_or("").to_string(), sketch: sketch.clone() };
    let pdf = pdf::render(&drawing, &opts, &info).map_err(Error::Unsupported)?;
    Ok(Job { sketch, pages, pdf })
}

/// The file Print Sketch writes for one print: the sketch's name kept to plain characters, and
/// the clock's reading (or nothing when it gives none), so each print is a file of its own.
pub fn job_file_name(sketch: &str, now: u64) -> String {
    let mut safe: String = sketch
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() || c == '-' || c == '_' || c == ' ' { c } else { '_' })
        .collect::<String>()
        .trim()
        .chars()
        .take(60)
        .collect();
    if safe.is_empty() {
        safe = "sketch".into();
    }
    if now == 0 {
        format!("{safe}.pdf")
    } else {
        format!("{safe} {now}.pdf")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn picks_the_only_or_the_active_sketch() {
        let one = json!({"active_sketch": null, "sketches": [{"id": 1, "name": "Sketch1", "visible": true}]});
        assert_eq!(choose(&one, "").unwrap(), "Sketch1");
        let two = json!({"active_sketch": 2, "sketches": [{"id": 1, "name": "A"}, {"id": 2, "name": "B"}]});
        assert_eq!(choose(&two, "").unwrap(), "B");
        let none = json!({"active_sketch": null, "sketches": [{"id": 1, "name": "A"}, {"id": 2, "name": "B"}]});
        assert!(matches!(choose(&none, ""), Err(Error::Input(..))));
        assert_eq!(choose(&none, "a").unwrap(), "A");
    }
}
