//! Tauri commands. Everything runs locally; the only file written is an export into ~/Downloads.

pub mod db;
pub mod decoder;
pub mod display;
pub mod forensics;
pub mod iokit;
pub mod machine;
pub mod models;
pub mod stress;
pub mod sysctl_info;
pub mod touchid;

use models::*;
use std::time::{SystemTime, UNIX_EPOCH};

fn now_unix() -> i64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_secs() as i64).unwrap_or(0)
}

pub fn take_snapshot() -> Snapshot {
    let mut system = sysctl_info::read();
    system.board_id = iokit::read_board_id();
    let mut battery = iokit::read_battery();
    if battery.source_class.is_some() {
        battery.smc_temps_c = iokit::read_smc_battery_temps();
    }
    let ssd = iokit::read_ssd();
    let model = system.hw_model.as_deref().and_then(db::find);
    let cat = db::catalog();
    let inputs = forensics::Inputs {
        system: &system,
        battery: &battery,
        ssd: &ssd,
        model,
        oem_codes: &cat.oem_codes,
        today: now_unix().div_euclid(86_400),
    };
    let derived = forensics::derive(&inputs);
    let verdict = forensics::evaluate(&inputs, &derived);
    Snapshot {
        taken_at_unix: now_unix(),
        app_version: env!("CARGO_PKG_VERSION"),
        catalog_built_at: cat.build_info.get("built_at").cloned(),
        model: model.cloned(),
        system,
        battery,
        ssd,
        derived,
        verdict,
    }
}

/// Plain-text summary for "Copy Diagnostic Summary".
pub fn summary_text(s: &Snapshot) -> String {
    let opt = |v: Option<String>| v.unwrap_or_else(|| "—".into());
    let d = &s.derived;
    let mut out = vec![
        format!("Am I Changed? {} — {}", s.app_version, s.verdict.headline),
        format!(
            "Mac: {} ({})",
            opt(s.model.as_ref().map(|m| m.marketing_name.clone())),
            opt(s.system.hw_model.clone())
        ),
        format!("macOS {} · {}", opt(s.system.os_version.clone()), opt(s.system.cpu_brand.clone())),
        format!(
            "Battery: {} {} · serial prefix {} · gauge {}",
            opt(s.battery.manufacturer.clone()),
            opt(s.battery.design_capacity.map(|v| format!("{v} mAh design"))),
            opt(s.battery.serial.as_ref().map(|v| v.chars().take(3).collect())),
            opt(s.battery.device_name.clone()),
        ),
        format!(
            "Health: macOS {} · raw {} · cycles {}",
            opt(d.os_health_pct.map(|v| format!("{v:.1}%"))),
            opt(d.raw_health_pct.map(|v| format!("{v:.1}%"))),
            opt(s.battery.cycle_count.map(|v| v.to_string())),
        ),
        format!(
            "Temperature: {} · SMC sensors {}",
            opt(d.temperature_c.map(|t| format!(
                "{t:.1} °C ({}, {})",
                d.temperature_unit.unwrap_or("?"),
                if d.temperature_unit_calibrated { "unit matched to SMC" } else { "unit assumed" }
            ))),
            if s.battery.smc_temps_c.is_empty() { "unavailable".into() } else { format!("{:.1?} °C", s.battery.smc_temps_c) },
        ),
        format!(
            "Made: {}",
            opt(d.manufacture_date.as_ref().map(|m| format!("{}-{:02} ({})", m.year, m.month, m.method)))
        ),
        format!(
            "SSD: {} · {}",
            opt(s.ssd.model.clone()),
            opt(s.ssd.smart.as_ref().map(|m| format!(
                "{} h on, {:.1} TB written, {}% used",
                m.power_on_hours,
                m.tb_written(),
                m.percentage_used
            ))),
        ),
        String::new(),
    ];
    out.extend(s.verdict.findings.iter().map(|f| format!("[{:?}] {}", f.severity, f.text)));
    out.join("\n")
}

/// Logs each UI call in debug builds, or when AMI_TRACE_IPC is set: CI's smoke test
/// uses it to prove the window's page loaded and reached the Rust side.
fn trace_ipc(cmd: &str) {
    if cfg!(debug_assertions) || std::env::var_os("AMI_TRACE_IPC").is_some() {
        eprintln!("ipc: {cmd}");
    }
}

#[tauri::command]
fn get_snapshot() -> Snapshot {
    trace_ipc("get_snapshot");
    take_snapshot()
}

#[tauri::command]
fn diagnostic_summary() -> String {
    trace_ipc("diagnostic_summary");
    summary_text(&take_snapshot())
}

#[tauri::command]
fn catalog_rows(query: Option<String>) -> Vec<CatalogRow> {
    trace_ipc("catalog_rows");
    db::search(query.as_deref().unwrap_or(""))
}

#[tauri::command]
fn get_model(hw_model: String) -> Option<Model> {
    trace_ipc("get_model");
    db::find(&hw_model).cloned()
}

#[tauri::command]
fn catalog_info() -> (std::collections::BTreeMap<String, String>, std::collections::BTreeMap<String, String>) {
    let c = db::catalog();
    (c.build_info.clone(), c.oem_codes.clone())
}

/// Writes the snapshot JSON into ~/Downloads and returns the path.
#[tauri::command]
fn export_snapshot(tests: Option<serde_json::Value>) -> Result<String, String> {
    trace_ipc("export_snapshot");
    let s = take_snapshot();
    let home = std::env::var("HOME").map_err(|e| e.to_string())?;
    let hw = s.system.hw_model.clone().unwrap_or_else(|| "Mac".into()).replace(',', "_");
    let path = std::path::Path::new(&home).join("Downloads").join(format!("AmIChanged-{hw}-{}.json", s.taken_at_unix));
    let mut v = serde_json::to_value(&s).map_err(|e| e.to_string())?;
    if let Some(t) = tests {
        v["mac_tests"] = t;
    }
    let json = serde_json::to_string_pretty(&v).map_err(|e| e.to_string())?;
    std::fs::write(&path, json).map_err(|e| format!("Couldn't write {}: {e}", path.display()))?;
    Ok(path.display().to_string())
}

#[derive(serde::Serialize)]
struct MachineReport {
    facts: machine::Facts,
    checks: Vec<machine::SpecCheck>,
    touch_id: touchid::TouchId,
    cooling: iokit::Cooling,
}

/// Hardware facts and their match against the catalog. Shows no prompts.
#[tauri::command]
fn machine_check() -> MachineReport {
    trace_ipc("machine_check");
    let facts = machine::facts();
    let model = sysctl_info::string("hw.model").and_then(|m| db::find(&m));
    let checks = machine::spec_checks(&facts, model);
    MachineReport { facts, checks, touch_id: touchid::status(), cooling: iokit::cooling() }
}

/// Runs on a worker thread so the window stays responsive.
#[tauri::command]
async fn cpu_stress(seconds: u32) -> stress::CpuResult {
    trace_ipc("cpu_stress");
    let threads = sysctl_info::int("hw.logicalcpu").unwrap_or(1).max(1) as usize;
    tauri::async_runtime::spawn_blocking(move || stress::run(seconds.clamp(5, 900), threads)).await.expect("stress thread")
}

/// CI only (AMI_SMOKE=1): the window runs its automatic tests and logs results here.
#[tauri::command]
fn smoke_mode() -> bool {
    std::env::var_os("AMI_SMOKE").is_some()
}

#[tauri::command]
fn smoke_log(line: String) {
    if smoke_mode() {
        eprintln!("smoke: {line}");
    }
}

#[tauri::command]
async fn touch_id_test() -> touchid::TouchId {
    trace_ipc("touch_id_test");
    tauri::async_runtime::spawn_blocking(touchid::test).await.expect("touch id thread")
}

/// Native print panel (WKWebView ignores window.print()); "Save as PDF" lives there.
#[tauri::command]
fn print_report(window: tauri::WebviewWindow) -> Result<(), String> {
    trace_ipc("print_report");
    window.print().map_err(|e| e.to_string())
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    tauri::Builder::default()
        .invoke_handler(tauri::generate_handler![
            get_snapshot,
            diagnostic_summary,
            catalog_rows,
            get_model,
            catalog_info,
            export_snapshot,
            print_report,
            machine_check,
            cpu_stress,
            touch_id_test,
            smoke_mode,
            smoke_log
        ])
        .run(tauri::generate_context!())
        .expect("error while running Am I Changed?");
}

/// GitHub's macOS runners are VMs: no battery, NVMe drive or SMC sensors to read.
#[cfg(test)]
pub(crate) fn no_real_hardware() -> bool {
    std::env::var_os("CI").is_some()
}

#[cfg(test)]
mod tests {
    #[test]
    fn live_snapshot_on_this_mac() {
        if crate::no_real_hardware() {
            return eprintln!("skipped: CI runners are VMs without Mac hardware");
        }
        let s = super::take_snapshot();
        let text = super::summary_text(&s);
        eprintln!("{text}");
        assert!(s.system.hw_model.is_some());
        assert!(s.ssd.smart.is_some(), "SMART: {:?}", s.ssd.smart_error);
        assert!(serde_json::to_string(&s).is_ok());
    }

    #[test]
    fn live_machine_check() {
        let r = super::machine_check();
        eprintln!("{}", serde_json::to_string_pretty(&r).unwrap());
        assert!(r.facts.physical_cores.is_some() && r.facts.logical_cores.is_some());
        if !crate::no_real_hardware() {
            assert!(r.facts.ssd_gb.is_some() && r.facts.display_px.is_some(), "{:?}", r.facts);
        }
    }
}
