//! "Test this Mac": what the hardware reports, and whether it matches a configuration
//! Apple sold for this model. The catalog's spec fields are Apple's own spec-sheet text
//! (several variants run together), so we pull out the numbers we can compare.

use crate::iokit;
use crate::models::Model;
use crate::sysctl_info::int;
use serde::Serialize;

#[derive(Debug, Default, Serialize)]
pub struct Facts {
    pub physical_cores: Option<i64>,
    pub logical_cores: Option<i64>,
    /// Apple silicon only: performance / efficiency core counts.
    pub perf_cores: Option<i64>,
    pub eff_cores: Option<i64>,
    pub mem_gb: Option<f64>,
    /// Internal SSD size in decimal GB, as on Apple's spec sheets.
    pub ssd_gb: Option<f64>,
    pub display_px: Option<(u32, u32)>,
    pub gpus: Vec<iokit::Gpu>,
    pub wifi: bool,
    pub bluetooth: bool,
}

pub fn facts() -> Facts {
    let nlevels = int("hw.nperflevels").unwrap_or(1);
    Facts {
        physical_cores: int("hw.physicalcpu"),
        logical_cores: int("hw.logicalcpu"),
        perf_cores: (nlevels > 1).then(|| int("hw.perflevel0.physicalcpu")).flatten(),
        eff_cores: (nlevels > 1).then(|| int("hw.perflevel1.physicalcpu")).flatten(),
        mem_gb: int("hw.memsize").map(|b| b as f64 / (1u64 << 30) as f64),
        ssd_gb: iokit::internal_disk_bytes().map(|b| b as f64 / 1e9),
        display_px: crate::display::builtin_native_px(),
        gpus: iokit::gpus(),
        wifi: iokit::any_service(&["AppleBCMWLANCore", "IO80211Controller", "IO80211ControllerV2"]),
        bluetooth: iokit::any_service(&["IOBluetoothHCIController", "IOBluetoothHostController"]),
    }
}

#[derive(Debug, Serialize, PartialEq)]
#[serde(rename_all = "lowercase")]
pub enum Status {
    Match,
    Mismatch,
    /// The catalog has no figure, or the Mac doesn't report one.
    Unknown,
}

#[derive(Debug, Serialize)]
pub struct SpecCheck {
    pub item: String,
    pub this_mac: String,
    pub catalog: String,
    pub status: Status,
}

/// Apple's text mixes hyphen look-alikes (U+2011) and soft hyphens; normalise them.
fn norm(s: &str) -> String {
    s.replace(['\u{2011}', '\u{2010}', '\u{2013}'], "-").replace('\u{ad}', "").to_lowercase()
}

/// Every integer written directly before `suffix`, e.g. "8-core cpu" -> 8.
fn numbers_before(text: &str, suffix: &str) -> Vec<u32> {
    let mut out = vec![];
    for (i, _) in text.match_indices(suffix) {
        let digits: String = text[..i].chars().rev().take_while(char::is_ascii_digit).collect();
        if let Ok(n) = digits.chars().rev().collect::<String>().parse() {
            if !out.contains(&n) {
                out.push(n);
            }
        }
    }
    out
}

/// CPU core counts Apple lists: "8-core CPU", "6-core Intel", "quad-core Intel", ...
fn cpu_core_options(cpu: &str) -> Vec<u32> {
    let t = norm(cpu);
    let mut out = numbers_before(&t, "-core cpu");
    out.extend(numbers_before(&t, "-core intel"));
    for (w, n) in [("dual-core", 2), ("quad-core", 4)] {
        if t.contains(w) {
            out.push(n);
        }
    }
    out.sort_unstable();
    out.dedup();
    out
}

/// Capacities in GB from text like "256GB SSD / Configurable to 1TB or 2TB".
fn capacities_gb(text: &str) -> Vec<u32> {
    let t = norm(text);
    let mut out = numbers_before(&t, "gb");
    out.extend(numbers_before(&t, "tb").into_iter().map(|n| n * 1000));
    out.retain(|&n| n > 0);
    out.sort_unstable();
    out.dedup();
    out
}

/// First "W-by-H" in the display text: Apple lists the native resolution first.
fn native_resolution(display: &str) -> Option<(u32, u32)> {
    let t = norm(display);
    let i = t.find("-by-")?;
    let w = t[..i].chars().rev().take_while(char::is_ascii_digit).collect::<String>().chars().rev().collect::<String>();
    let h: String = t[i + 4..].chars().take_while(char::is_ascii_digit).collect();
    Some((w.parse().ok()?, h.parse().ok()?))
}

fn list(v: &[u32], unit: &str) -> String {
    v.iter().map(|n| format!("{n}{unit}")).collect::<Vec<_>>().join(", ")
}

fn check(item: &str, this_mac: Option<String>, options: &[u32], unit: &str, ok: impl Fn(u32) -> bool) -> SpecCheck {
    let status = match (&this_mac, options.is_empty()) {
        (Some(_), false) if options.iter().any(|&o| ok(o)) => Status::Match,
        (Some(_), false) => Status::Mismatch,
        _ => Status::Unknown,
    };
    SpecCheck {
        item: item.into(),
        this_mac: this_mac.unwrap_or_else(|| "not reported".into()),
        catalog: if options.is_empty() { "not in catalog".into() } else { list(options, unit) },
        status,
    }
}

pub fn spec_checks(f: &Facts, m: Option<&Model>) -> Vec<SpecCheck> {
    let field = |get: fn(&Model) -> &Option<String>| m.and_then(|m| get(m).as_deref()).unwrap_or("");
    let cpu = field(|m| &m.cpu_options);
    let gpu = format!("{cpu} {}", field(|m| &m.gpu_options));
    let mut out = vec![];

    let cores = cpu_core_options(cpu);
    let split = match (f.perf_cores, f.eff_cores) {
        (Some(p), Some(e)) => format!(" ({p} performance + {e} efficiency)"),
        _ => String::new(),
    };
    out.push(check("CPU cores", f.physical_cores.map(|c| format!("{c}{split}")), &cores, "", |o| Some(o as i64) == f.physical_cores));

    let gpu_cores = numbers_before(&norm(&gpu), "-core gpu");
    let ag = f.gpus.iter().find_map(|g| g.cores);
    if !gpu_cores.is_empty() || ag.is_some() {
        out.push(check("GPU cores", ag.map(|c| c.to_string()), &gpu_cores, "", |o| Some(o as i64) == ag));
    }

    // Memory: the OS reports GiB; Apple sells whole GB sizes.
    let ram = capacities_gb(field(|m| &m.ram_specs));
    out.push(check("Memory", f.mem_gb.map(|g| format!("{g:.0} GB")), &ram, " GB", |o| f.mem_gb.is_some_and(|g| (g - o as f64).abs() < 0.6)));

    // SSD: the disk reports a bit less than its marketed size (e.g. 251 GB for "256GB").
    let ssd = capacities_gb(field(|m| &m.ssd_specs));
    out.push(check("SSD size", f.ssd_gb.map(|g| format!("{g:.0} GB")), &ssd, " GB", |o| {
        f.ssd_gb.is_some_and(|g| g <= o as f64 * 1.001 && g >= o as f64 * 0.95)
    }));

    let res = native_resolution(field(|m| &m.display_specs));
    let status = match (f.display_px, res) {
        (Some(a), Some(b)) if a == b => Status::Match,
        (Some(_), Some(_)) => Status::Mismatch,
        _ => Status::Unknown,
    };
    out.push(SpecCheck {
        item: "Built-in screen".into(),
        this_mac: f.display_px.map_or("not reported".into(), |(w, h)| format!("{w} × {h}")),
        catalog: res.map_or("not in catalog".into(), |(w, h)| format!("{w} × {h}")),
        status,
    });
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_apple_spec_text() {
        let m1 = "Apple M1 chip / 8-core CPU with 4 perform\u{ad}ance cores and 4 efficiency cores / 7-core GPU, 8-core GPU / 16-core Neural Engine";
        assert_eq!(cpu_core_options(m1), vec![8]);
        assert_eq!(numbers_before(&norm(m1), "-core gpu"), vec![7, 8]);
        let intel = "2.0GHz quad\u{2011}core 10th\u{2011}generation Intel Core i5 / Configurable to 2.3GHz 8-core Intel Core i9";
        assert_eq!(cpu_core_options(intel), vec![4, 8]);
        assert_eq!(capacities_gb("128GB SSD / Configurable to / 256GB SSD, 512GB SSD, 1TB, or 2TB / 78 (U.S.) keys"), vec![128, 256, 512, 1000, 2000]);
        assert_eq!(capacities_gb("8GB of 2133MHz LPDDR3 onboard memory / Configurable to 16GB"), vec![8, 16]);
        assert_eq!(
            native_resolution("Retina display / 13.3-inch; 2560-by-1600 native resolution / Supported scaled resolutions: / 1680 by 1050"),
            Some((2560, 1600))
        );
    }

    #[test]
    fn flags_a_swapped_ssd_and_accepts_marketed_sizes() {
        let mut m: Model = serde_json::from_value(serde_json::json!({
            "hw_model": "X1,1", "family": "MacBook Pro", "marketing_name": "x", "arch": "arm64",
            "cpu_options": "8-core CPU", "ram_specs": "8GB / 16GB", "ssd_specs": "256GB SSD / 512GB",
            "display_specs": "2560-by-1600 native resolution"
        }))
        .unwrap();
        let f = Facts { physical_cores: Some(8), mem_gb: Some(16.0), ssd_gb: Some(251.0), display_px: Some((2560, 1600)), ..Default::default() };
        let c = spec_checks(&f, Some(&m));
        assert!(c.iter().all(|c| c.status == Status::Match), "{c:?}");
        let f2 = Facts { ssd_gb: Some(1000.2), ..f };
        assert_eq!(spec_checks(&f2, Some(&m))[2].status, Status::Mismatch);
        m.ssd_specs = None;
        assert_eq!(spec_checks(&f2, Some(&m))[2].status, Status::Unknown);
    }
}
