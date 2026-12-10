//! What UI Automation reports for a window, and how long it takes:
//!
//!   cargo run --release --example live_uia -- Notepad
fn main() {
    let title = std::env::args().nth(1).expect("usage: live_uia <title part>");
    let (id, name) =
        ivred::platform::list_windows().into_iter().find(|(_, t)| t.contains(&title)).expect("no such window");
    let registry = ivred::detect::Registry::with_default_rules();
    let reader = ivred::platform::WindowText::new(id).expect("UI Automation");
    let find = |t: &str| {
        registry.scan(t, ivred::detect::Source::Ocr, |_| true).into_iter().map(|m| m.range).collect::<Vec<_>>()
    };
    for _ in 0..3 {
        let t0 = std::time::Instant::now();
        let layout = reader.read(&find);
        println!(
            "{name}: {} ms, {} values, {} known",
            t0.elapsed().as_millis(),
            layout.values.len(),
            layout.known.len()
        );
        for v in &layout.values {
            println!("  value {v:?}");
        }
    }
}
