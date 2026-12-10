//! Renders a PDF from a saved `sketch.inspect` reply off the app:
//! cargo run --example render -- reply.json out.pdf [options-json]
fn main() {
    let a: Vec<String> = std::env::args().collect();
    let reply: serde_json::Value = serde_json::from_str(&std::fs::read_to_string(&a[1]).unwrap()).unwrap();
    let opts: serde_json::Value = a.get(3).map(|s| serde_json::from_str(s).unwrap()).unwrap_or_default();
    let doc = serde_json::json!({"name": "test", "active_sketch": null, "sketches": [{"id": 1, "name": "Sketch1"}]});
    let pdf = sketch_print::export(&opts, &mut |c, _| Ok(if c == "document.inspect" { doc.clone() } else { reply.clone() })).unwrap();
    std::fs::write(&a[2], pdf).unwrap();
}
