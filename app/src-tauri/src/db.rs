//! The hardware catalog, compiled into the binary. Lookups always join on hw_model.

use crate::models::{Catalog, CatalogRow, Model};
use std::sync::OnceLock;

static JSON: &str = include_str!("../data/mac_hardware.json");
static CATALOG: OnceLock<Catalog> = OnceLock::new();

pub fn catalog() -> &'static Catalog {
    CATALOG.get_or_init(|| serde_json::from_str(JSON).expect("embedded mac_hardware.json is invalid"))
}

pub fn find(hw_model: &str) -> Option<&'static Model> {
    catalog().models.iter().find(|m| m.hw_model == hw_model)
}

fn row(m: &Model) -> CatalogRow {
    let b = m.battery.as_ref();
    CatalogRow {
        hw_model: m.hw_model.clone(),
        marketing_name: m.marketing_name.clone(),
        family: m.family.clone(),
        arch: m.arch.clone(),
        a_number: m.a_number.clone(),
        emc_number: m.emc_number.clone(),
        chip_family: m.chip_family.clone(),
        intro_ym: m.intro_ym,
        disc_ym: m.disc_ym,
        design_wh: b.and_then(|b| b.design_wh),
        design_mah: b.and_then(|b| b.design_mah),
        battery_part: b.and_then(|b| b.battery_part.clone()),
        parts_count: m.parts.len(),
    }
}

fn haystack(m: &Model) -> String {
    let b = m.battery.as_ref();
    let mut s = vec![
        m.hw_model.clone(),
        m.marketing_name.clone(),
        m.family.clone(),
        m.arch.clone(),
    ];
    s.extend(
        [&m.a_number, &m.emc_number, &m.board_id, &m.logic_board_num, &m.chip_family]
            .into_iter()
            .flatten()
            .cloned(),
    );
    if let Some(b) = b {
        s.extend([b.battery_part.clone(), b.apple_service_pn.clone(), b.gauge_ic.clone()].into_iter().flatten());
        s.extend(b.design_wh.map(|w| format!("{w}wh {w} wh")));
        s.extend(b.design_mah.map(|v| format!("{v}mah {v} mah")));
    }
    s.extend(m.oems.iter().flat_map(|o| [o.oem_code.clone(), o.oem_name.clone(), o.serial_prefix.clone()]));
    s.extend(m.releases.iter().filter_map(|r| r.marketing_name.clone()));
    s.extend(m.parts.iter().flat_map(|p| [p.apple_service_pn.clone(), p.part_code.clone()]).flatten());
    s.join(" ").to_lowercase()
}

pub fn rows() -> Vec<CatalogRow> {
    let mut v: Vec<_> = catalog().models.iter().map(row).collect();
    v.sort_by(|a, b| b.intro_ym.cmp(&a.intro_ym).then(a.hw_model.cmp(&b.hw_model)));
    v
}

/// Every whitespace-separated term must appear somewhere in the model's searchable text.
pub fn search(query: &str) -> Vec<CatalogRow> {
    let terms: Vec<String> = query.split_whitespace().map(str::to_lowercase).collect();
    if terms.is_empty() {
        return rows();
    }
    let mut v: Vec<_> = catalog()
        .models
        .iter()
        .filter(|m| {
            let h = haystack(m);
            terms.iter().all(|t| h.contains(t.as_str()))
        })
        .map(row)
        .collect();
    v.sort_by(|a, b| b.intro_ym.cmp(&a.intro_ym).then(a.hw_model.cmp(&b.hw_model)));
    v
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn embedded_catalog_loads() {
        let c = catalog();
        assert!(c.models.len() >= 100, "{}", c.models.len());
        assert!(c.oem_codes.contains_key("DSY"));
        assert!(c.build_info.contains_key("built_at"));
    }

    #[test]
    fn joins_on_hw_model_not_a_number() {
        // A2338 is both the M1 (MacBookPro17,1) and M2 (Mac14,7) 13" Pro.
        let m1 = find("MacBookPro17,1").unwrap();
        let m2 = find("Mac14,7").unwrap();
        assert_ne!(m1.marketing_name, m2.marketing_name);
        assert!(find("A2338").is_none());
        let hits: Vec<_> = search("a2338").into_iter().map(|r| r.hw_model).collect();
        assert!(hits.contains(&"MacBookPro17,1".into()) && hits.contains(&"Mac14,7".into()), "{hits:?}");
    }

    #[test]
    fn search_terms_are_anded() {
        assert!(search("").len() == catalog().models.len());
        let r = search("macbook air m2");
        assert!(!r.is_empty() && r.iter().all(|r| r.family == "MacBook Air"));
        assert!(search("zzzz-not-a-mac").is_empty());
        assert!(search("macbookpro15,1").iter().any(|r| r.hw_model == "MacBookPro15,1"));
    }
}
