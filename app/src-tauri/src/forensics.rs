//! Verdict engine. Each rule adds a plain-English finding; the verdict is the worst finding,
//! and "original" is only claimed when the evidence for it is actually present.

use crate::decoder::{self, add_months};
use crate::models::*;
use std::collections::BTreeMap;

pub struct Inputs<'a> {
    pub system: &'a SystemInfo,
    pub battery: &'a BatteryTelemetry,
    pub ssd: &'a SsdTelemetry,
    pub model: Option<&'a Model>,
    pub oem_codes: &'a BTreeMap<String, String>,
    /// Today, days since 1970-01-01.
    pub today: i64,
}

fn pct(a: i64, b: i64) -> Option<f64> {
    (b > 0).then(|| a as f64 * 100.0 / b as f64)
}

/// macOS "Maximum Capacity". Intel publishes MaxCapacity in mAh; Apple silicon publishes it as a
/// percentage (100) and the health figure comes from NominalChargeCapacity.
pub fn os_health_pct(b: &BatteryTelemetry) -> Option<f64> {
    let design = b.design_capacity?;
    match (b.max_capacity, b.nominal_charge_capacity) {
        (Some(m), _) if m > 100 => pct(m, design),
        (_, Some(n)) => pct(n, design),
        (Some(m), None) => Some(m as f64),
        _ => None,
    }
}

pub fn derive(i: &Inputs) -> Derived {
    let b = i.battery;
    let (ty, _, _) = decoder::civil_from_days(i.today);
    let spec = i.model.and_then(|m| m.battery.as_ref());
    let temp = b.temperature_raw.or(b.virtual_temperature_raw).and_then(|raw| {
        decoder::temperature(raw, spec.and_then(|s| s.temp_unit.as_deref()), &b.smc_temps_c)
    });
    let date = decoder::manufacture_date(b.manufacture_date_raw, b.serial.as_deref(), i.model.and_then(|m| m.intro_ym), ty);
    let age_days = date.as_ref().map(|d| i.today - decoder::days_from_civil(d.year, d.month, d.day.unwrap_or(15)));
    let power_w = b.battery_power_mw.map(|p| p as f64 / 1000.0).or_else(|| {
        let a = b.instant_amperage_ma.or(b.amperage_ma)?;
        Some(b.voltage_mv? as f64 * a as f64 / 1e6)
    });
    let spread = (b.cell_voltage_mv.len() >= 2)
        .then(|| b.cell_voltage_mv.iter().max().unwrap() - b.cell_voltage_mv.iter().min().unwrap());
    let poh = i.ssd.smart.as_ref().map(|s| s.power_on_hours as f64);
    Derived {
        os_health_pct: os_health_pct(b),
        raw_health_pct: b.raw_max_capacity.zip(b.design_capacity).and_then(|(r, d)| pct(r, d)),
        temperature_c: temp.map(|t| t.0),
        temperature_unit: temp.map(|t| t.1),
        temperature_unit_calibrated: temp.is_some_and(|t| t.2),
        power_w,
        cell_spread_mv: spread,
        manufacture_date: date,
        age_days,
        // 65535 means "not computed yet"; on external power the figure is meaningless.
        time_to_empty_min: b
            .avg_time_to_empty_min
            .filter(|&t| t != 65535 && b.external_connected != Some(true)),
        ssd_hours_per_cycle: poh.zip(b.cycle_count).filter(|&(_, c)| c > 0).map(|(h, c)| h / c as f64),
    }
}

struct Rules {
    f: Vec<Finding>,
    aftermarket: bool,
    replaced_by_date: bool,
}

impl Rules {
    fn add(&mut self, code: &'static str, severity: Severity, text: String) {
        self.f.push(Finding { code, severity, text });
    }
}

fn ym_text(ym: i64) -> String {
    format!("{}-{:02}", ym / 100, ym % 100)
}

pub fn evaluate(i: &Inputs, d: &Derived) -> Verdict {
    let b = i.battery;
    let mut r = Rules { f: vec![], aftermarket: false, replaced_by_date: false };

    if b.source_class.is_none() || !b.present {
        return Verdict {
            level: Level::Grey,
            headline: "NO INTERNAL BATTERY FOUND".into(),
            findings: vec![Finding { code: "no_battery", severity: Severity::Info, text: "The I/O Registry has no AppleSmartBattery entry.".into() }],
        };
    }
    let hw = i.system.hw_model.as_deref().unwrap_or("unknown");
    let model = i.model;
    let spec = model.and_then(|m| m.battery.as_ref());
    let src = |field: &str| model.and_then(|m| m.sources.get(field)).map(String::as_str);
    match model {
        Some(m) => r.add("model", Severity::Info, format!("{hw} is {} in the embedded catalog.", m.marketing_name)),
        None => r.add("model_unknown", Severity::Warning, format!("{hw} is not in the embedded catalog, so the pack can't be compared with a reference.")),
    }

    // --- OEM ---
    let maker = b.manufacturer.clone().unwrap_or_default();
    if maker.is_empty() {
        r.aftermarket = true;
        r.add("oem_missing", Severity::Changed, "The battery reports no cell manufacturer. Apple's suppliers always fill this in.".into());
    } else if let Some(name) = i.oem_codes.get(&maker) {
        r.add("oem_known", Severity::Ok, format!("Cell maker \"{maker}\" is {name}, a known Apple battery supplier."));
    } else {
        r.aftermarket = true;
        r.add("oem_unknown", Severity::Changed, format!("Cell maker \"{maker}\" is not one of Apple's known battery suppliers."));
    }
    if let (Some(serial), Some(m)) = (b.serial.as_deref(), model) {
        let prefix: String = serial.chars().take(3).collect();
        match m.oems.iter().find(|o| o.serial_prefix == prefix && o.oem_code == maker) {
            Some(o) => r.add("serial_prefix_seen", Severity::Ok, format!(
                "Serial prefix {prefix} with maker {maker} has been measured on {} pack(s) of this model.", o.samples.unwrap_or(1))),
            None => r.add("serial_prefix_new", Severity::Info, format!(
                "Serial prefix {prefix} hasn't been recorded for this model yet. That is not evidence either way.")),
        }
    }

    // --- gauge chip ---
    if let (Some(dev), Some(ic)) = (b.device_name.as_deref(), spec.and_then(|s| s.gauge_ic.as_deref())) {
        if src("batteries.gauge_ic") == Some("measured") {
            if dev.eq_ignore_ascii_case(ic) {
                r.add("gauge_match", Severity::Ok, format!("Fuel-gauge chip {dev} matches the one measured on genuine packs."));
            } else {
                r.add("gauge_mismatch", Severity::Warning, format!("Fuel-gauge chip is {dev}; genuine packs of this model measured {ic}."));
            }
        }
    }

    // --- design capacity ---
    let mut capacity_ok = false;
    if let (Some(dc), Some(ref_mah)) = (b.design_capacity, spec.and_then(|s| s.design_mah)) {
        let measured = src("batteries.design_mah") == Some("measured");
        let base_tol = spec.and_then(|s| s.mah_tolerance).unwrap_or(45);
        // Non-measured references are retail labels that differ from the BMS value by up to ~200 mAh.
        let tol = if measured { base_tol } else { base_tol.max(ref_mah * 3 / 100) };
        let from = src("batteries.design_mah").unwrap_or("catalog");
        let diff = dc - ref_mah;
        if diff.abs() <= tol {
            capacity_ok = true;
            r.add("design_ok", Severity::Ok, format!("Design capacity {dc} mAh matches the reference {ref_mah} mAh ({from}, ±{tol})."));
        } else if measured {
            r.aftermarket = true;
            r.add("design_mismatch", Severity::Changed, format!(
                "Design capacity {dc} mAh is {diff:+} mAh off the {ref_mah} mAh measured on genuine packs (allowed ±{tol})."));
        } else {
            r.add("design_mismatch_unverified", Severity::Warning, format!(
                "Design capacity {dc} mAh is {diff:+} mAh off the {ref_mah} mAh listed by {from}. That reference isn't a measured value."));
        }
    } else if let (Some(dc), Some(wh), Some(v)) = (b.design_capacity, spec.and_then(|s| s.design_wh), spec.and_then(|s| s.nominal_v)) {
        let calc = dc as f64 * v / 1000.0;
        if (calc - wh).abs() / wh <= 0.04 {
            capacity_ok = true;
            r.add("design_wh_ok", Severity::Ok, format!("Design capacity {dc} mAh × {v} V = {calc:.1} Wh, consistent with Apple's {wh} Wh."));
        } else {
            r.add("design_wh_mismatch", Severity::Warning, format!("Design capacity {dc} mAh × {v} V = {calc:.1} Wh, but Apple specifies {wh} Wh."));
        }
    }

    // --- manufacture date vs production window ---
    match (&d.manufacture_date, model) {
        (Some(date), Some(m)) => {
            let ym = date.ym();
            let how = if date.method == "sbs" { "the gauge" } else { "the pack serial (estimate)" };
            match m.disc_ym.filter(|&x| x != 999912) {
                Some(disc) if ym > add_months(disc, 2) => {
                    r.replaced_by_date = true;
                    r.add("made_after_disc", Severity::Changed, format!(
                        "Battery made {} (from {how}), after this model left production in {} — so it is not the factory pack.",
                        ym_text(ym), ym_text(disc)));
                }
                _ => {
                    if let Some(intro) = m.intro_ym.filter(|&x| ym < add_months(x, -12)) {
                        r.add("made_before_intro", Severity::Warning, format!(
                            "Battery made {} (from {how}), over a year before this model launched in {}.", ym_text(ym), ym_text(intro)));
                    } else {
                        r.add("made_in_window", Severity::Ok, format!(
                            "Battery made {} (from {how}), within this model's production period.", ym_text(ym)));
                        r.add("service_caveat", Severity::Info,
                            "A genuine Apple battery fitted while this model was still on sale reads the same as the factory pack.".into());
                    }
                }
            }
        }
        (None, _) => r.add("date_unknown", Severity::Warning, "The battery's manufacture date can't be read.".into()),
        _ => {}
    }

    // --- tamper / health rules ---
    let cycles = b.cycle_count;
    let poh = i.ssd.smart.as_ref().map(|s| s.power_on_hours as f64);
    if let (Some(t), Some(c)) = (b.total_operating_time_h, cycles) {
        if t > 150 && c <= 10 {
            if poh.is_some_and(|h| h > 150.0) {
                r.add("cycle_reset", Severity::Tamper, format!(
                    "Cycle count {c} but the gauge has run {t} h and the SSD {:.0} h: the cycle counter looks reset.", poh.unwrap()));
            } else {
                r.add("cycle_reset_possible", Severity::Warning, format!(
                    "Cycle count {c} with {t} h of gauge operating time. Possible counter reset, not confirmed by SSD hours."));
            }
        }
    }
    if let (Some(os), Some(raw)) = (d.os_health_pct, d.raw_health_pct) {
        if os >= 97.0 && raw < os - 7.5 {
            r.add("spoofed_health", Severity::Tamper, format!(
                "macOS shows {os:.0}% health but the cells' raw capacity is {raw:.1}% of design: the reported health is inflated."));
        }
    }
    if let (Some(fcc), Some(raw)) = (b.full_charge_capacity, b.raw_max_capacity) {
        if fcc > raw + 150 {
            r.add("capacity_inflation", Severity::Tamper, format!(
                "Full-charge capacity {fcc} mAh is {} mAh above the raw measured {raw} mAh.", fcc - raw));
        }
    }
    if b.qmax.len() >= 2 && b.qmax.iter().all(|&q| q == b.qmax[0]) {
        if cycles.is_some_and(|c| c > 50) {
            r.add("cloned_qmax", Severity::Tamper, format!(
                "All {} cell banks report the identical Qmax {} mAh after {} cycles: typical of a copied gauge memory dump.",
                b.qmax.len(), b.qmax[0], cycles.unwrap()));
        } else {
            r.add("identical_qmax", Severity::Info, "All cell banks report the same Qmax, which is normal before the gauge's first learning cycles.".into());
        }
    }
    if let (Some(h), Some(c)) = (poh, cycles) {
        if h > 800.0 && c < 15 {
            r.add("ssd_vs_cycles", Severity::Warning, format!(
                "SSD has {h:.0} power-on hours but the battery only {c} cycles. Normal if the Mac lives on the charger; otherwise the battery is newer than the Mac."));
        }
    }
    if let Some(s) = d.cell_spread_mv.filter(|&s| s > 40) {
        r.add("cell_imbalance", Severity::Warning, format!("Cell voltages differ by {s} mV (over 40 mV): the cells are out of balance."));
    }
    if b.permanent_failure_status.is_some_and(|p| p != 0) {
        r.add("permanent_failure", Severity::Warning, format!("The gauge reports a permanent-failure flag ({:#x}).", b.permanent_failure_status.unwrap()));
    }

    // --- verdict ---
    let tamper = r.f.iter().any(|f| f.severity == Severity::Tamper);
    let oem_known = r.f.iter().any(|f| f.code == "oem_known");
    let in_window = r.f.iter().any(|f| f.code == "made_in_window");
    let brand_new = cycles.is_some_and(|c| c <= 5) && capacity_ok && oem_known && poh.is_some_and(|h| h < 30.0);
    let (level, headline) = if tamper {
        (Level::Red, "TAMPERED — BOOSTED BMS DETECTED")
    } else if r.aftermarket {
        (Level::Amber, "CHANGED — THIRD-PARTY AFTERMARKET PACK")
    } else if r.replaced_by_date && oem_known {
        (Level::Amber, "CHANGED — GENUINE APPLE SERVICE PACK")
    } else if r.replaced_by_date {
        (Level::Amber, "CHANGED — REPLACEMENT PACK")
    } else if model.is_none() || !oem_known || !in_window {
        (Level::Grey, "UNDETERMINED — NOT ENOUGH EVIDENCE")
    } else if brand_new {
        (Level::Green, "NOT CHANGED — BRAND-NEW FACTORY BATTERY")
    } else {
        (Level::Green, "NOT CHANGED — ORIGINAL FACTORY BATTERY")
    };
    r.f.sort_by(|a, b| b.severity.cmp(&a.severity));
    Verdict { level, headline: headline.into(), findings: r.f }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::decoder::days_from_civil;

    fn mbp15_1() -> Model {
        crate::db::find("MacBookPro15,1").unwrap().clone()
    }

    /// This Mac's real readings (MacBookPro15,1, December 2026).
    fn this_mac() -> BatteryTelemetry {
        BatteryTelemetry {
            present: true,
            source_class: Some("AppleSmartBattery".into()),
            serial: Some("F5D8357AHY1J67VAY".into()),
            manufacturer: Some("DSY".into()),
            device_name: Some("bq20z451".into()),
            cycle_count: Some(509),
            design_capacity: Some(7336),
            max_capacity: Some(5680),
            raw_max_capacity: Some(5680),
            manufacture_date_raw: Some(62887786721843),
            voltage_mv: Some(12485),
            amperage_ma: Some(-18),
            temperature_raw: Some(2980),
            external_connected: Some(true),
            avg_time_to_empty_min: Some(18167),
            permanent_failure_status: Some(0),
            total_operating_time_h: Some(46027),
            qmax: vec![6806, 6839, 6818],
            cell_voltage_mv: vec![4161, 4161, 4163],
            smc_temps_c: vec![27.1, 25.8, 27.1],
            ..Default::default()
        }
    }

    fn run(b: &BatteryTelemetry, ssd_poh: Option<u128>, model: Option<&Model>) -> (Derived, Verdict) {
        let system = SystemInfo { hw_model: Some("MacBookPro15,1".into()), ..Default::default() };
        let ssd = SsdTelemetry {
            present: true,
            smart: ssd_poh.map(|h| SmartLog { power_on_hours: h, ..Default::default() }),
            ..Default::default()
        };
        let i = Inputs { system: &system, battery: b, ssd: &ssd, model, oem_codes: &crate::db::catalog().oem_codes, today: days_from_civil(2026, 12, 16) };
        let d = derive(&i);
        let v = evaluate(&i, &d);
        (d, v)
    }

    fn codes(v: &Verdict) -> Vec<&str> {
        v.findings.iter().map(|f| f.code).collect()
    }

    #[test]
    fn this_mac_is_original() {
        let m = mbp15_1();
        let (d, v) = run(&this_mac(), Some(9000), Some(&m));
        assert_eq!(v.level, Level::Green, "{v:#?}");
        assert_eq!(v.headline, "NOT CHANGED — ORIGINAL FACTORY BATTERY");
        assert!(codes(&v).contains(&"design_ok") && codes(&v).contains(&"oem_known") && codes(&v).contains(&"made_in_window"));
        assert_eq!(d.time_to_empty_min, None, "hidden on external power");
        assert_eq!(d.cell_spread_mv, Some(2));
        assert_eq!(d.temperature_unit, Some("deciK"));
        assert!((d.os_health_pct.unwrap() - 77.4).abs() < 0.1);
        assert!((d.power_w.unwrap() + 0.2247).abs() < 1e-3);
    }

    #[test]
    fn unknown_maker_is_aftermarket() {
        let m = mbp15_1();
        let mut b = this_mac();
        b.manufacturer = Some("XYZ".into());
        assert_eq!(run(&b, Some(9000), Some(&m)).1.headline, "CHANGED — THIRD-PARTY AFTERMARKET PACK");
        b.manufacturer = None;
        assert_eq!(run(&b, Some(9000), Some(&m)).1.level, Level::Amber);
    }

    #[test]
    fn measured_capacity_mismatch_is_aftermarket() {
        let m = mbp15_1();
        let mut b = this_mac();
        b.design_capacity = Some(8000);
        let (_, v) = run(&b, Some(9000), Some(&m));
        assert!(codes(&v).contains(&"design_mismatch"));
        assert_eq!(v.level, Level::Amber);
    }

    #[test]
    fn made_after_discontinuation_is_service_pack() {
        let m = mbp15_1();
        let mut b = this_mac();
        b.manufacture_date_raw = Some(((2022 - 1980) << 9) | (6 << 5) | 1);
        let (_, v) = run(&b, Some(9000), Some(&m));
        assert_eq!(v.headline, "CHANGED — GENUINE APPLE SERVICE PACK", "{v:#?}");
    }

    #[test]
    fn cycle_reset_needs_corroboration_for_red() {
        let m = mbp15_1();
        let mut b = this_mac();
        b.cycle_count = Some(3);
        let (_, v) = run(&b, Some(9000), Some(&m));
        assert_eq!(v.level, Level::Red);
        assert!(codes(&v).contains(&"cycle_reset"));
        let (_, v) = run(&b, None, Some(&m));
        assert!(codes(&v).contains(&"cycle_reset_possible"));
        assert_ne!(v.level, Level::Red);
    }

    #[test]
    fn spoofed_health_and_inflation() {
        let m = mbp15_1();
        let mut b = this_mac();
        b.max_capacity = Some(7300);
        let (_, v) = run(&b, Some(9000), Some(&m));
        assert!(codes(&v).contains(&"spoofed_health"));
        let mut b = this_mac();
        b.full_charge_capacity = Some(6000);
        assert!(codes(&run(&b, Some(9000), Some(&m)).1).contains(&"capacity_inflation"));
    }

    #[test]
    fn identical_qmax_only_red_after_learning() {
        let m = mbp15_1();
        let mut b = this_mac();
        b.qmax = vec![7000, 7000, 7000];
        assert!(codes(&run(&b, Some(9000), Some(&m)).1).contains(&"cloned_qmax"));
        b.cycle_count = Some(2);
        b.total_operating_time_h = Some(20);
        let (_, v) = run(&b, Some(9000), Some(&m));
        assert!(codes(&v).contains(&"identical_qmax"));
        assert_ne!(v.level, Level::Red);
    }

    #[test]
    fn brand_new_mac() {
        let m = mbp15_1();
        let mut b = this_mac();
        b.cycle_count = Some(1);
        b.total_operating_time_h = Some(4);
        b.max_capacity = Some(7336);
        b.raw_max_capacity = Some(7336);
        let (_, v) = run(&b, Some(6), Some(&m));
        assert_eq!(v.headline, "NOT CHANGED — BRAND-NEW FACTORY BATTERY", "{v:#?}");
    }

    #[test]
    fn ssd_hours_vs_cycles_is_only_a_warning() {
        let m = mbp15_1();
        let mut b = this_mac();
        b.cycle_count = Some(12);
        b.total_operating_time_h = Some(100);
        let (_, v) = run(&b, Some(5000), Some(&m));
        assert!(codes(&v).contains(&"ssd_vs_cycles"));
        assert_eq!(v.level, Level::Green);
    }

    #[test]
    fn cell_imbalance_warning() {
        let m = mbp15_1();
        let mut b = this_mac();
        b.cell_voltage_mv = vec![4100, 4161, 4163];
        assert!(codes(&run(&b, Some(9000), Some(&m)).1).contains(&"cell_imbalance"));
    }

    #[test]
    fn unknown_model_is_undetermined() {
        let (_, v) = run(&this_mac(), Some(9000), None);
        assert_eq!(v.level, Level::Grey);
    }

    #[test]
    fn no_battery() {
        let (_, v) = run(&BatteryTelemetry::default(), None, None);
        assert_eq!(v.headline, "NO INTERNAL BATTERY FOUND");
    }

    #[test]
    fn apple_silicon_health_uses_nominal() {
        let b = BatteryTelemetry { design_capacity: Some(6075), max_capacity: Some(100), nominal_charge_capacity: Some(5800), ..Default::default() };
        assert!((os_health_pct(&b).unwrap() - 95.47).abs() < 0.01);
    }
}
