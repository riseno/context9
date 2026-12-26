//! The funding files: `.github/FUNDING.yml`, `funding.json` (<https://fundingjson.org>) and
//! `funding/ledger.json`.

use std::path::Path;

use app::funding::{self, Ledger};
use laravel::testing::prelude::*;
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

#[laravel::test]
async fn the_funding_page_shows_the_ledger_with_its_total_and_gap(app: Application) -> laravel::Result<()> {
    let ledger: Ledger = serde_json::from_str(&read("funding/ledger.json"))?;
    let cost: i64 = json("funding/ledger.json")["monthlyCost"]
        .as_array()
        .unwrap()
        .iter()
        .map(|line| cents(&line["usd"]))
        .sum();
    let received = cents(&json("funding/ledger.json")["receivedMonthlyUsd"]);

    let response = app.get("/funding").await;
    response
        .assert_ok()
        .assert_head()
        .title("Funding · context9")
        .has("description");
    let page = response.assert_inertia();
    page.component("Funding");
    let props = &page.page().props;
    assert_eq!(serde_json::from_value::<Ledger>(props["ledger"].clone())?, ledger);
    assert_eq!(cents(&props["total"]), cost);
    assert_eq!(cents(&props["gap"]), (cost - received).max(0));
    Ok(())
}

#[test]
fn the_gap_is_what_the_total_lacks_and_never_below_zero() {
    assert_eq!(funding::gap(49.70, 0.0), 49.70);
    assert_eq!(funding::gap(49.70, 20.0), 29.70);
    assert_eq!(funding::gap(49.70, 49.70), 0.0);
    assert_eq!(funding::gap(49.70, 100.0), 0.0);
}

#[test]
fn the_footer_and_the_readme_link_to_the_funding_page() {
    assert!(read("resources/js/layouts/Site.tsx").contains(r#"href="/funding""#));
    assert!(read("README.md").contains("/funding)"));
}

#[test]
fn a_ledger_month_that_is_not_yyyy_mm_is_refused() {
    let with = |updated: &str| {
        let mut ledger = json("funding/ledger.json");
        ledger["updated"] = updated.into();
        serde_json::from_value::<Ledger>(ledger).map(|ledger| ledger.updated)
    };
    for good in ["2026-01", "2026-12"] {
        assert_eq!(with(good).unwrap(), good);
    }
    for bad in [
        "2026-00",
        "2026-13",
        "2026-1",
        "26-12",
        "2026-12-01",
        "December 2026",
        "",
    ] {
        assert!(with(bad).is_err(), "{bad:?}");
    }
}
