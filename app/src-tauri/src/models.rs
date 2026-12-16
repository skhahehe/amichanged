//! Typed structs shared by the readers, the catalog and the verdict engine.
//! Every telemetry field is `Option`: a missing key is reported as missing, never defaulted.

use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

// ---------- live telemetry ----------

#[derive(Debug, Clone, Default, Serialize)]
pub struct SystemInfo {
    pub hw_model: Option<String>,
    pub cpu_brand: Option<String>,
    pub mem_bytes: Option<u64>,
    pub os_version: Option<String>,
    pub os_build: Option<String>,
    /// Architecture of the hardware ("arm64" / "x86_64"), not of this process.
    pub arch: Option<String>,
    /// True when this process runs under Rosetta.
    pub translated: bool,
    /// IOPlatformExpertDevice "board-id" (Intel Macs; usually absent on Apple silicon).
    pub board_id: Option<String>,
}

#[derive(Debug, Clone, Default, Serialize)]
pub struct BatteryTelemetry {
    pub present: bool,
    pub serial: Option<String>,
    pub manufacturer: Option<String>,
    pub device_name: Option<String>,
    pub firmware_version: Option<String>,
    pub cycle_count: Option<i64>,
    pub design_capacity: Option<i64>,
    /// Intel: mAh. Apple Silicon: percent. See `forensics::os_health_pct`.
    pub max_capacity: Option<i64>,
    pub raw_max_capacity: Option<i64>,
    pub nominal_charge_capacity: Option<i64>,
    pub full_charge_capacity: Option<i64>,
    pub raw_current_capacity: Option<i64>,
    pub current_capacity: Option<i64>,
    /// Exactly as the registry holds it; decoded by `decoder::manufacture_date`.
    pub manufacture_date_raw: Option<i64>,
    pub voltage_mv: Option<i64>,
    pub amperage_ma: Option<i64>,
    pub instant_amperage_ma: Option<i64>,
    pub battery_power_mw: Option<i64>,
    pub temperature_raw: Option<i64>,
    pub virtual_temperature_raw: Option<i64>,
    pub external_connected: Option<bool>,
    pub is_charging: Option<bool>,
    pub avg_time_to_empty_min: Option<i64>,
    pub avg_time_to_full_min: Option<i64>,
    pub permanent_failure_status: Option<i64>,
    pub total_operating_time_h: Option<i64>,
    pub qmax: Vec<i64>,
    pub cell_voltage_mv: Vec<i64>,
    pub weighted_ra: Vec<i64>,
    /// SMC battery thermistors (°C), read separately from the gauge.
    pub smc_temps_c: Vec<f64>,
    /// Which registry class the values came from.
    pub source_class: Option<String>,
}

#[derive(Debug, Clone, Default, Serialize)]
pub struct SsdTelemetry {
    pub present: bool,
    pub model: Option<String>,
    pub firmware: Option<String>,
    pub controller_class: Option<String>,
    pub smart: Option<SmartLog>,
    /// Why SMART is missing, when it is.
    pub smart_error: Option<String>,
}

/// Fields of the 512-byte NVMe SMART / Health Information log page (NVMe base spec, log id 02h).
#[derive(Debug, Clone, Default, Serialize, PartialEq)]
pub struct SmartLog {
    pub critical_warning: u8,
    pub temperature_c: i32,
    pub available_spare_pct: u8,
    pub available_spare_threshold_pct: u8,
    pub percentage_used: u8,
    /// One data unit = 1000 × 512 bytes.
    pub data_units_read: u128,
    pub data_units_written: u128,
    pub power_cycles: u128,
    pub power_on_hours: u128,
    pub unsafe_shutdowns: u128,
    pub media_errors: u128,
}

impl SmartLog {
    pub fn tb_written(&self) -> f64 {
        self.data_units_written as f64 * 512_000.0 / 1e12
    }
    pub fn tb_read(&self) -> f64 {
        self.data_units_read as f64 * 512_000.0 / 1e12
    }
}

// ---------- embedded catalog (shape of pipeline/dist/mac_hardware.json) ----------

#[derive(Debug, Clone, Deserialize, Serialize)]
pub struct Catalog {
    pub build_info: BTreeMap<String, String>,
    pub oem_codes: BTreeMap<String, String>,
    pub models: Vec<Model>,
}

#[derive(Debug, Clone, Deserialize, Serialize)]
pub struct Model {
    pub hw_model: String,
    pub a_number: Option<String>,
    pub emc_number: Option<String>,
    pub board_id: Option<String>,
    pub logic_board_num: Option<String>,
    pub family: String,
    pub marketing_name: String,
    pub arch: String,
    pub chip_family: Option<String>,
    pub cpu_options: Option<String>,
    pub gpu_options: Option<String>,
    pub ram_specs: Option<String>,
    pub ssd_specs: Option<String>,
    pub display_specs: Option<String>,
    pub ports_io: Option<String>,
    pub intro_ym: Option<i64>,
    pub disc_ym: Option<i64>,
    pub serial_model_codes: Option<String>,
    pub battery: Option<BatterySpec>,
    #[serde(default)]
    pub parts: Vec<Part>,
    #[serde(default)]
    pub oems: Vec<Oem>,
    #[serde(default)]
    pub releases: Vec<Release>,
    /// "table.field" -> winning source ("measured", "apple", "ifixit", ...).
    #[serde(default)]
    pub sources: BTreeMap<String, String>,
}

#[derive(Debug, Clone, Deserialize, Serialize)]
pub struct BatterySpec {
    pub battery_part: Option<String>,
    pub apple_service_pn: Option<String>,
    pub design_mah: Option<i64>,
    pub mah_tolerance: Option<i64>,
    pub design_wh: Option<f64>,
    pub nominal_v: Option<f64>,
    pub cells_series: Option<i64>,
    pub gauge_ic: Option<String>,
    pub temp_unit: Option<String>,
}

#[derive(Debug, Clone, Deserialize, Serialize)]
pub struct Part {
    pub category: String,
    pub part_name: String,
    pub apple_service_pn: Option<String>,
    pub part_code: Option<String>,
    pub color_variant: Option<String>,
    pub notes: Option<String>,
    pub source_url: Option<String>,
}

#[derive(Debug, Clone, Deserialize, Serialize)]
pub struct Oem {
    pub oem_code: String,
    pub oem_name: String,
    pub serial_prefix: String,
    pub samples: Option<i64>,
    pub verified_genuine: Option<i64>,
}

#[derive(Debug, Clone, Deserialize, Serialize)]
pub struct Release {
    pub marketing_name: Option<String>,
    pub a_numbers: Option<String>,
    pub released: Option<String>,
    pub discontinued: Option<String>,
    pub colors: Option<String>,
    pub order_numbers: Option<String>,
    pub source: Option<String>,
    pub source_url: Option<String>,
}

/// Compact row for the catalog tab: everything searchable, no parts list.
#[derive(Debug, Clone, Serialize)]
pub struct CatalogRow {
    pub hw_model: String,
    pub marketing_name: String,
    pub family: String,
    pub arch: String,
    pub a_number: Option<String>,
    pub emc_number: Option<String>,
    pub chip_family: Option<String>,
    pub intro_ym: Option<i64>,
    pub disc_ym: Option<i64>,
    pub design_wh: Option<f64>,
    pub design_mah: Option<i64>,
    pub battery_part: Option<String>,
    pub parts_count: usize,
}

// ---------- verdict ----------

#[derive(Debug, Clone, Copy, Serialize, PartialEq, Eq, PartialOrd, Ord)]
#[serde(rename_all = "lowercase")]
pub enum Level {
    Green,
    Amber,
    Red,
    /// Not enough data to say anything honest.
    Grey,
}

#[derive(Debug, Clone, Copy, Serialize, PartialEq, Eq, PartialOrd, Ord)]
#[serde(rename_all = "lowercase")]
pub enum Severity {
    Info,
    Ok,
    Warning,
    Changed,
    Tamper,
}

#[derive(Debug, Clone, Serialize)]
pub struct Finding {
    pub code: &'static str,
    pub severity: Severity,
    pub text: String,
}

#[derive(Debug, Clone, Serialize)]
pub struct DecodedDate {
    pub year: i32,
    pub month: u32,
    /// None when only year/week is known.
    pub day: Option<u32>,
    /// "sbs" | "serial_ywwd"
    pub method: &'static str,
    pub note: String,
}

impl DecodedDate {
    pub fn ym(&self) -> i64 {
        self.year as i64 * 100 + self.month as i64
    }
}

#[derive(Debug, Clone, Serialize)]
pub struct Derived {
    pub os_health_pct: Option<f64>,
    pub raw_health_pct: Option<f64>,
    pub temperature_c: Option<f64>,
    pub temperature_unit: Option<&'static str>,
    /// True when the unit was chosen by agreement with the SMC thermistors, not assumed.
    pub temperature_unit_calibrated: bool,
    pub power_w: Option<f64>,
    pub cell_spread_mv: Option<i64>,
    pub manufacture_date: Option<DecodedDate>,
    pub age_days: Option<i64>,
    /// AvgTimeToEmpty, hidden (None) while on external power.
    pub time_to_empty_min: Option<i64>,
    pub ssd_hours_per_cycle: Option<f64>,
}

#[derive(Debug, Clone, Serialize)]
pub struct Verdict {
    pub level: Level,
    pub headline: String,
    pub findings: Vec<Finding>,
}

#[derive(Debug, Clone, Serialize)]
pub struct Snapshot {
    pub taken_at_unix: i64,
    pub app_version: &'static str,
    pub catalog_built_at: Option<String>,
    pub system: SystemInfo,
    pub battery: BatteryTelemetry,
    pub ssd: SsdTelemetry,
    pub model: Option<Model>,
    pub derived: Derived,
    pub verdict: Verdict,
}
