//! The M7 close-out: every item of the brief is closed or accepted (`docs/m7/REVIEW-LEDGER.md`).

use std::fs;

const LEDGER: &str = include_str!("../docs/m7/REVIEW-LEDGER.md");

/// The cells of each row of the first table, header and separator left out.
fn rows() -> Vec<Vec<String>> {
    LEDGER
        .lines()
        .skip_while(|line| !line.starts_with("| #"))
        .take_while(|line| line.starts_with('|'))
        .skip(2)
        .map(|line| {
            line.trim_matches('|')
                .split('|')
                .map(|cell| cell.trim().to_string())
                .collect()
        })
        .collect()
}

/// A `file::name` pair must name a test in `tests/` or a module of `src/ingest/`.
fn exists(test: &str) -> bool {
    let Some((file, name)) = test.split_once("::") else {
        return false;
    };
    let root = env!("CARGO_MANIFEST_DIR");
    ["tests", "src/ingest"].iter().any(|dir| {
        fs::read_to_string(format!("{root}/{dir}/{file}.rs")).is_ok_and(|text| text.contains(&format!("fn {name}(")))
    })
}

#[test]
fn the_ten_items_are_closed_or_accepted() {
    let rows = rows();
    let numbers: Vec<&str> = rows.iter().map(|row| row[0].as_str()).collect();
    assert_eq!(numbers, ["1", "2", "3", "4", "5", "6", "7", "8", "9", "10"]);
    for row in rows {
        assert_eq!(row.len(), 4, "a row needs four cells: {}", row[0]);
        let (test, fixed_in) = (&row[2], &row[3]);
        assert!(!fixed_in.is_empty(), "no \"Fixed in\" for item {}", row[0]);
        let named: Vec<&str> = test.split('`').skip(1).step_by(2).collect();
        for name in &named {
            assert!(exists(name), "item {}: no test {name}", row[0]);
        }
        assert!(
            fixed_in.starts_with("accepted") || (!named.is_empty() && fixed_in.contains('`')),
            "item {} names no commit and test, and is not accepted",
            row[0]
        );
    }
}

#[test]
fn launch_m7_lists_every_production_step() {
    let launch = include_str!("../docs/ops/LAUNCH-M7.md");
    assert!(launch.contains("performed by the owner/deployer only; the implementer runs none of it."));
    let steps: Vec<&str> = launch.split("\n## ").skip(1).collect();
    let numbers: Vec<&str> = steps.iter().map(|step| step.split('.').next().unwrap_or("")).collect();
    assert_eq!(numbers, ["1", "2", "3", "4", "5", "6", "7", "8", "9", "10", "11"]);
    for step in steps {
        assert!(
            step.contains("```") || step.contains("dashboard"),
            "no command and no dashboard: {}",
            step.lines().next().unwrap_or("")
        );
    }
}
