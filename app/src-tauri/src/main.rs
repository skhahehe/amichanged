// Hide the console window on Windows release builds (no-op on macOS).
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

fn main() {
    // Headless check of the readers, e.g. to confirm the sandboxed, signed build can still read SMART/SMC.
    if std::env::args().any(|a| a == "--print-summary") {
        println!("{}", am_i_changed_lib::summary_text(&am_i_changed_lib::take_snapshot()));
        return;
    }
    if std::env::args().any(|a| a == "--print-json") {
        println!("{}", serde_json::to_string_pretty(&am_i_changed_lib::take_snapshot()).unwrap());
        return;
    }
    am_i_changed_lib::run()
}
