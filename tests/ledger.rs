//! The M5 review ledger (`docs/m5/REVIEW-LEDGER.md`): every item the two reviews left open says
//! what fixed it, or which accepted risk covers it.

const LEDGER: &str = include_str!("../docs/m5/REVIEW-LEDGER.md");

/// The cells of each row of the first table, header and separator left out.
fn rows() -> Vec<Vec<String>> {
    LEDGER
        .lines()
        .skip_while(|line| !line.starts_with("| Item"))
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

#[test]
fn every_open_item_is_closed_or_accepted() {
    let rows = rows();
    assert!(rows.len() >= 18, "the ledger lost rows: {}", rows.len());
    for row in rows {
        assert_eq!(row.len(), 4, "a row needs four cells: {}", row[0]);
        let fixed_in = &row[3];
        assert!(!fixed_in.is_empty(), "no \"Fixed in\" for: {}", row[0]);
        assert!(!fixed_in.contains("TODO"), "an unfinished \"Fixed in\" for: {}", row[0]);
        let commit_or_accepted =
            fixed_in.contains('`') || fixed_in.starts_with("base") || fixed_in.starts_with("accepted");
        assert!(
            commit_or_accepted,
            "\"Fixed in\" names no commit and is not accepted: {}",
            row[0]
        );
    }
}
