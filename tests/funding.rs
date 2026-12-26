//! The funding files: `.github/FUNDING.yml`, `funding.json` (<https://fundingjson.org>) and
//! `funding/ledger.json`.

use std::path::Path;

use serde_json::Value;

fn read(path: &str) -> String {
    std::fs::read_to_string(Path::new(env!("CARGO_MANIFEST_DIR")).join(path)).unwrap()
}

fn json(path: &str) -> Value {
    serde_json::from_str(&read(path)).unwrap()
}

fn cents(usd: &Value) -> i64 {
    (usd.as_f64().unwrap() * 100.0).round() as i64
}

#[test]
fn funding_yml_names_riseno() {
    let yml: serde_yaml::Value = serde_yaml::from_str(&read(".github/FUNDING.yml")).unwrap();
    assert_eq!(yml["github"].as_str(), Some("riseno"));
}

#[test]
fn funding_json_is_a_manifest() {
    let manifest = json("funding.json");
    for key in [
        "/version",
        "/entity",
        "/projects",
        "/funding/channels",
        "/funding/plans",
    ] {
        assert!(manifest.pointer(key).is_some(), "{key}");
    }
}

#[test]
fn funding_json_states_the_monthly_cost() {
    let ledger = json("funding/ledger.json");
    let lines = ledger["monthlyCost"].as_array().unwrap();
    let total: i64 = lines.iter().map(|line| cents(&line["usd"])).sum();
    let manifest = json("funding.json");
    let plans = manifest["funding"]["plans"].as_array().unwrap();
    assert!(
        plans
            .iter()
            .any(|plan| plan["frequency"] == "monthly" && plan["currency"] == "USD" && cents(&plan["amount"]) == total),
        "no monthly USD plan of {total} cents"
    );
}
