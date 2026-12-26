//! The M6 close-out: the loose ends are closed or accepted (`docs/m6/REVIEW-LEDGER.md`), and the
//! steps left for the owner are in two lists that no script performs.

use std::{fs, path::Path};

const LEDGER: &str = include_str!("../docs/m6/REVIEW-LEDGER.md");
const GO_PUBLIC: &str = include_str!("../docs/ops/GO-PUBLIC.md");
const LAUNCH: &str = include_str!("../docs/ops/LAUNCH.md");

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

/// Every file under `dir`, as its path from the repository root and its text.
fn files(dir: &str) -> Vec<(String, String)> {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    let mut found = Vec::new();
    for entry in fs::read_dir(root.join(dir)).unwrap() {
        let entry = entry.unwrap();
        let path = format!("{dir}/{}", entry.file_name().to_string_lossy());
        if entry.file_type().unwrap().is_dir() {
            found.extend(files(&path));
        } else if let Ok(text) = fs::read_to_string(entry.path()) {
            found.push((path, text));
        }
    }
    found
}

/// The command lines of a list's fenced blocks.
fn commands(list: &str) -> impl Iterator<Item = &str> {
    list.split("```")
        .skip(1)
        .step_by(2)
        .flat_map(|block| block.lines().skip(1))
        .map(str::trim)
        .filter(|line| !line.is_empty() && !line.starts_with('#'))
}

#[test]
fn every_loose_end_is_closed_or_accepted() {
    let rows = rows();
    assert!(rows.len() >= 8, "the ledger lost rows: {}", rows.len());
    for row in rows {
        assert_eq!(row.len(), 4, "a row needs four cells: {}", row[0]);
        let (test, fixed_in) = (&row[2], &row[3]);
        assert!(!fixed_in.is_empty(), "no \"Fixed in\" for: {}", row[0]);
        assert!(!fixed_in.contains("TODO"), "unfinished: {}", row[0]);
        let accepted = fixed_in.starts_with("accepted");
        assert!(
            accepted || (fixed_in.contains('`') && test.contains('`')),
            "names no commit and test, and is not accepted: {}",
            row[0]
        );
    }
}

#[test]
fn the_owner_lists_say_who_does_them() {
    for list in [LAUNCH, GO_PUBLIC] {
        assert!(list.contains("Performed by the owner only"));
    }
    assert!(GO_PUBLIC.contains("Never executed by an agent"));

    let owner_commands: Vec<&str> = commands(LAUNCH).chain(commands(GO_PUBLIC)).collect();
    assert!(owner_commands.len() >= 8, "the lists lost their commands");
    for (path, script) in files("scripts").into_iter().chain(files("deploy")) {
        // A script a list names is one the owner runs.
        if LAUNCH.contains(&path) || GO_PUBLIC.contains(&path) {
            continue;
        }
        for command in &owner_commands {
            assert!(!script.contains(command), "{path} performs: {command}");
        }
    }
}

#[test]
fn go_public_never_pushes_or_flips_in_a_script() {
    for (path, text) in files("scripts").into_iter().chain(files(".github")) {
        assert!(!text.contains("--visibility"), "{path} changes visibility");
    }
}
