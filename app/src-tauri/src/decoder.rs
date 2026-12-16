//! Decoders: battery manufacture date (SBS word or serial), temperature units, calendar math.

use crate::models::DecodedDate;

/// Smart Battery Data spec ManufactureDate word: day 0-4, month 5-8, year-1980 9-15.
pub fn sbs_date(raw: i64) -> Option<(i32, u32, u32)> {
    if !(1..=0xFFFF).contains(&raw) {
        return None;
    }
    let raw = raw as u32;
    let (d, m, y) = (raw & 31, (raw >> 5) & 15, ((raw >> 9) & 127) as i32 + 1980);
    ((1..=12).contains(&m) && (1..=31).contains(&d) && (1990..=2100).contains(&y)).then_some((y, m, d))
}

/// Some Intel gauges publish ManufactureDate as an ASCII string packed into an integer
/// (e.g. 62887786721843 = "924023"). Its layout is undocumented, so we only expose the text.
pub fn packed_ascii(raw: i64) -> Option<String> {
    if raw <= 0xFFFF {
        return None;
    }
    let bytes: Vec<u8> = raw.to_be_bytes().into_iter().skip_while(|&b| b == 0).collect();
    bytes.iter().all(|b| b.is_ascii_alphanumeric()).then(|| String::from_utf8_lossy(&bytes).into_owned())
}

/// Apple pack serials: chars 0-2 = maker/site prefix, char 3 = last digit of year, chars 4-5 = week.
/// shortcut: convention observed on Desay/Simplo/Sunwoda packs, not documented by Apple;
/// confirm per OEM as more measured packs land in the catalog.
pub fn serial_ywwd(serial: &str, earliest_year: Option<i32>, now_year: i32) -> Option<(i32, u32)> {
    let c: Vec<char> = serial.chars().collect();
    if c.len() < 6 {
        return None;
    }
    let digit = c[3].to_digit(10)? as i32;
    let week: u32 = format!("{}{}", c[4], c[5]).parse().ok()?;
    if !(1..=53).contains(&week) {
        return None;
    }
    // Latest year ending in `digit` that is not in the future.
    let year = now_year - (now_year - digit).rem_euclid(10);
    if earliest_year.is_some_and(|min| year < min) {
        return None;
    }
    let month = ((week - 1) * 7 / 30 + 1).min(12);
    Some((year, month))
}

/// Best available manufacture date: SBS word first, then the pack serial.
pub fn manufacture_date(raw: Option<i64>, serial: Option<&str>, intro_ym: Option<i64>, now_year: i32) -> Option<DecodedDate> {
    if let Some((y, m, d)) = raw.and_then(sbs_date) {
        return Some(DecodedDate { year: y, month: m, day: Some(d), method: "sbs", note: "Gauge ManufactureDate (Smart Battery Data word)".into() });
    }
    // A pack can be built up to a year before its Mac launches.
    let earliest = intro_ym.map(|ym| (ym / 100) as i32 - 1);
    let (y, m) = serial_ywwd(serial?, earliest, now_year)?;
    let mut note = "Estimated from the pack serial's year/week digits (unverified convention)".to_string();
    if let Some(txt) = raw.and_then(packed_ascii) {
        note.push_str(&format!("; gauge date field holds \"{txt}\", whose format is undocumented"));
    }
    Some(DecodedDate { year: y, month: m, day: None, method: "serial_ywwd", note })
}

pub fn add_months(ym: i64, n: i64) -> i64 {
    let total = (ym / 100) * 12 + (ym % 100 - 1) + n;
    (total / 12) * 100 + total % 12 + 1
}

/// Temperature candidates from the gauge's raw value.
pub fn temp_candidates(raw: i64) -> [(&'static str, f64); 2] {
    [("deciK", raw as f64 / 10.0 - 273.15), ("centiC", raw as f64 / 100.0)]
}

/// Pick the gauge temperature unit. With SMC thermistor readings, take the candidate that agrees
/// with them; otherwise the catalog's (assumed) unit, as long as it gives a plausible value.
pub fn temperature(raw: i64, catalog_unit: Option<&str>, smc: &[f64]) -> Option<(f64, &'static str, bool)> {
    if raw <= 0 {
        return None; // 0 = the gauge hasn't reported a reading
    }
    let plausible = |c: f64| (-10.0..=90.0).contains(&c);
    let cands: Vec<_> = temp_candidates(raw).into_iter().filter(|&(_, c)| plausible(c)).collect();
    if cands.is_empty() {
        return None;
    }
    if !smc.is_empty() {
        let mean = smc.iter().sum::<f64>() / smc.len() as f64;
        let (u, c) = cands.iter().copied().min_by(|a, b| (a.1 - mean).abs().total_cmp(&(b.1 - mean).abs()))?;
        return Some((c, u, true));
    }
    // The catalog says "centiK" for Apple silicon, which would give about -240 °C for typical
    // readings; centi-°C is the only plausible reading of that, so map it.
    let want = match catalog_unit {
        Some("deciK") => "deciK",
        Some(_) => "centiC",
        None => "deciK",
    };
    let (u, c) = cands.iter().copied().find(|&(u, _)| u == want).unwrap_or(cands[0]);
    Some((c, u, false))
}

// ---------- calendar ----------

/// Days since 1970-01-01 for a civil date (Howard Hinnant's algorithm).
pub fn days_from_civil(y: i32, m: u32, d: u32) -> i64 {
    let y = if m <= 2 { y - 1 } else { y } as i64;
    let era = y.div_euclid(400);
    let yoe = y - era * 400;
    let m = m as i64;
    let doy = (153 * (if m > 2 { m - 3 } else { m + 9 }) + 2) / 5 + d as i64 - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146097 + doe - 719468
}

pub fn civil_from_days(z: i64) -> (i32, u32, u32) {
    let z = z + 719468;
    let era = z.div_euclid(146097);
    let doe = z - era * 146097;
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = (doy - (153 * mp + 2) / 5 + 1) as u32;
    let m = if mp < 10 { mp + 3 } else { mp - 9 } as u32;
    let y = (yoe + era * 400 + (m <= 2) as i64) as i32;
    (y, m, d)
}

/// "N yrs, N mos, N days" split of a day count.
pub fn span(days: i64) -> (i64, i64, i64) {
    let y = days / 365;
    let rest = days - y * 365;
    let m = (rest as f64 / 30.4375) as i64;
    (y, m, rest - (m as f64 * 30.4375) as i64)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sbs_word() {
        // 2019-03-14: (39 << 9) | (3 << 5) | 14
        let raw = (39 << 9) | (3 << 5) | 14;
        assert_eq!(sbs_date(raw), Some((2019, 3, 14)));
        assert_eq!(sbs_date(0), None);
        assert_eq!(sbs_date(62887786721843), None);
        assert_eq!(sbs_date((39 << 9) | (13 << 5) | 1), None, "month 13");
    }

    #[test]
    fn packed_ascii_from_this_mac() {
        assert_eq!(packed_ascii(62887786721843).as_deref(), Some("924023"));
        assert_eq!(packed_ascii(1234), None);
    }

    #[test]
    fn serial_year_week() {
        // This Mac's pack: F5D 8 35 ... -> 2018, week 35 (late August).
        assert_eq!(serial_ywwd("F5D8357AHY1J67VAY", Some(2017), 2026), Some((2018, 8)));
        // Digit 4 on a 2023 model is 2024, not 2014.
        assert_eq!(serial_ywwd("F8Y4021XXXX", Some(2022), 2026), Some((2024, 1)));
        // Week 00 / 54 is not a week.
        assert_eq!(serial_ywwd("F5D8007", None, 2026), None);
        assert_eq!(serial_ywwd("F5D8547", None, 2026), None);
        // A year before the earliest plausible one is rejected, not wrapped.
        assert_eq!(serial_ywwd("F5D9017", Some(2020), 2026), None);
    }

    #[test]
    fn date_prefers_sbs_then_serial() {
        let d = manufacture_date(Some((39 << 9) | (3 << 5) | 14), Some("F5D8357"), Some(201807), 2026).unwrap();
        assert_eq!((d.method, d.ym()), ("sbs", 201903));
        let d = manufacture_date(Some(62887786721843), Some("F5D8357AHY1J67VAY"), Some(201807), 2026).unwrap();
        assert_eq!((d.method, d.ym()), ("serial_ywwd", 201808));
        assert!(d.note.contains("924023"));
    }

    #[test]
    fn months() {
        assert_eq!(add_months(201911, 2), 202001);
        assert_eq!(add_months(202012, 1), 202101);
        assert_eq!(add_months(202001, -1), 201912);
    }

    #[test]
    fn temperature_units() {
        // Spec formula check: deciK 2980 -> 24.85 °C.
        assert!((temp_candidates(2980)[0].1 - 24.85).abs() < 1e-9);
        // SMC at ~26 °C picks deciK (24.85) over centi-°C (29.8).
        let (c, u, cal) = temperature(2980, Some("deciK"), &[27.1, 25.8, 27.1]).unwrap();
        assert_eq!((u, cal), ("deciK", true));
        assert!((c - 24.85).abs() < 1e-9);
        // SMC at ~30 °C picks centi-°C.
        assert_eq!(temperature(2980, Some("deciK"), &[30.2]).unwrap().1, "centiC");
        // No SMC: catalog "centiK" maps to centi-°C.
        assert_eq!(temperature(3050, Some("centiK"), &[]).unwrap(), (30.5, "centiC", false));
        // Nothing plausible.
        assert_eq!(temperature(0, Some("deciK"), &[]), None);
    }

    #[test]
    fn calendar_roundtrip() {
        assert_eq!(days_from_civil(1970, 1, 1), 0);
        assert_eq!(days_from_civil(2000, 3, 1), 11017);
        for z in [-1000, 0, 11017, 20000, 29000] {
            let (y, m, d) = civil_from_days(z);
            assert_eq!(days_from_civil(y, m, d), z);
        }
        assert_eq!(span(365 + 61), (1, 2, 1));
        assert_eq!(span(30), (0, 0, 30));
    }
}
