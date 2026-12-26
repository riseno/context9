//! The funding files: `.github/FUNDING.yml`, `funding.json` (<https://fundingjson.org>),
//! `funding/ledger.json` and `funding/sponsors.json`, and the rule that sponsorship buys nothing.

use std::path::{Path, PathBuf};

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
fn the_footer_and_the_readme_link_to_the_funding_and_sponsors_pages() {
    for page in ["/funding", "/sponsors"] {
        assert!(read("resources/js/layouts/Site.tsx").contains(&format!(r#"href="{page}""#)));
        assert!(read("README.md").contains(&format!("{page})")));
    }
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

#[laravel::test]
async fn the_sponsors_page_shows_the_tiers_the_sponsors_and_the_rule(app: Application) -> laravel::Result<()> {
    let response = app.get("/sponsors").await;
    response
        .assert_ok()
        .assert_head()
        .title("Sponsors · context9")
        .has("description");
    let page = response.assert_inertia();
    page.component("Sponsors");
    let props = &page.page().props;
    let tiers: Vec<_> = props["tiers"]
        .as_array()
        .unwrap()
        .iter()
        .map(|tier| (tier["usd"].as_u64().unwrap(), tier["name"].as_str().unwrap()))
        .collect();
    assert_eq!(
        tiers,
        [(5, "Thank you"), (25, "Supporter"), (100, "Backer"), (500, "Sponsor")]
    );
    assert_eq!(
        props["sponsors"],
        serde_json::to_value(funding::listed(&read("funding/sponsors.json"))?)?
    );
    assert_eq!(
        props["rule"],
        "Sponsorship buys acknowledgement only, never ranking, priority, limits or features. \
         If money runs short, the service lowers its caps; it never charges."
    );
    Ok(())
}

#[test]
fn a_sponsor_shows_only_what_their_tier_buys() {
    let entry = |name: &str, tier: u32, url: &str, logo: &str| serde_json::json!({ "name": name, "tier": tier, "url": url, "logo": logo });
    let url = "https://example.com";
    let logo = "/sponsors/acme.svg";
    let file = serde_json::json!({ "sponsors": [
        entry("thanked", 5, url, logo),
        entry("supporter", 25, url, logo),
        entry("backer", 100, url, logo),
        entry("sponsor", 500, url, logo),
        entry("plain http", 500, "http://example.com", "https://example.com/acme.svg"),
        entry("script", 500, "javascript:alert(1)", "/sponsors/../favicon.ico"),
    ] });

    let shown: Vec<_> = funding::listed(&file.to_string())
        .unwrap()
        .into_iter()
        .map(|sponsor| (sponsor.name, sponsor.url, sponsor.logo))
        .collect();

    let row = |name: &str, url: Option<&str>, logo: Option<&str>| {
        (name.to_owned(), url.map(str::to_owned), logo.map(str::to_owned))
    };
    assert_eq!(
        shown,
        [
            row("supporter", None, None),
            row("backer", None, Some(logo)),
            row("sponsor", Some(url), Some(logo)),
            row("plain http", None, None),
            row("script", None, None),
        ]
    );
}

#[test]
fn every_listed_logo_is_a_file_under_public() {
    for sponsor in funding::listed(&read("funding/sponsors.json")).unwrap() {
        if let Some(logo) = sponsor.logo {
            assert!(
                Path::new(env!("CARGO_MANIFEST_DIR"))
                    .join(format!("public{logo}"))
                    .is_file(),
                "{logo}"
            );
        }
    }
}

fn rust_files(dir: &Path, found: &mut Vec<PathBuf>) {
    for entry in std::fs::read_dir(dir).unwrap() {
        let path = entry.unwrap().path();
        if path.is_dir() {
            rust_files(&path, found);
        } else if path.extension().is_some_and(|extension| extension == "rs") {
            found.push(path);
        }
    }
}

#[test]
fn ranking_code_reads_nothing_from_sponsor_data() {
    /// The data's module, its declaration, the two page handlers and the routes to them.
    const MAY_MENTION: [&str; 4] = [
        "src/funding.rs",
        "src/lib.rs",
        "src/http/handlers/pages.rs",
        "src/routes/web.rs",
    ];
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    let mut files = Vec::new();
    rust_files(&root.join("src"), &mut files);
    rust_files(&root.join("crates"), &mut files);

    for searched in ["src/retrieval", "crates/context9-core"] {
        assert!(
            files.iter().any(|file| file.starts_with(root.join(searched))),
            "no file scanned under {searched}"
        );
    }
    let mentions: Vec<_> = files
        .iter()
        .filter(|file| !MAY_MENTION.iter().any(|allowed| **file == root.join(allowed)))
        .filter(|file| {
            let source = std::fs::read_to_string(file).unwrap().to_lowercase();
            source.contains("funding") || source.contains("sponsor")
        })
        .collect();
    assert!(mentions.is_empty(), "{mentions:?}");
}
