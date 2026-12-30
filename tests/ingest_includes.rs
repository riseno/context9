use app::ingest::includes::{expand, targets};

const APP: &str = "from fastapi import FastAPI\n\napp = FastAPI()\n";
const NOTES: &str = "one\n# --8<-- [start:part]\ntwo\nthree\n# --8<-- [end:part]\nfour\n";

fn repo(path: &str) -> Option<String> {
    match path {
        "docs_src/first/app.py" => Some(APP.to_owned()),
        "docs_src/notes.txt" => Some(NOTES.to_owned()),
        _ => None,
    }
}

#[test]
fn a_fastapi_marker_becomes_the_code_it_names() {
    let page = "Run it:\n\n{* ../../docs_src/first/app.py hl[3] *}\n\nDone.\n";

    let expanded = expand(page, "docs/en/first.md", repo);

    assert_eq!(
        expanded,
        format!("Run it:\n\n```py\n{}\n```\n\nDone.\n", APP.trim_end())
    );
}

#[test]
fn a_snippet_marker_is_put_in_as_it_is_in_a_fence() {
    let page = "```python\n--8<-- \"docs_src/first/app.py\"\n```\n";

    assert_eq!(expand(page, "docs/first.md", repo), format!("```python\n{APP}```\n"));
}

#[test]
fn a_snippet_takes_lines_or_a_section() {
    let lines = "--8<-- \"docs_src/notes.txt:2:4\"\n";
    let section = "--8<-- \"docs_src/notes.txt:part\"\n";

    // Lines 2 to 4 hold the section's marks, which never show.
    assert_eq!(expand(lines, "README.md", repo), "two\nthree\n");
    assert_eq!(expand(section, "README.md", repo), "two\nthree\n");
}

#[test]
fn the_block_form_lists_a_path_a_line() {
    let page = "--8<--\ndocs_src/first/app.py\nmissing.py\n--8<--\nafter\n";

    assert_eq!(expand(page, "README.md", repo), format!("{APP}after\n"));
}

#[test]
fn a_marker_with_no_target_is_dropped() {
    let page = "Before\n{* ../../docs_src/gone.py *}\n--8<-- \"nowhere.md\"\n{* ../../../../etc/passwd *}\nAfter\n";

    assert_eq!(expand(page, "docs/en/first.md", repo), "Before\nAfter\n");
}

#[test]
fn markers_in_a_fence_that_show_the_syntax_stay() {
    let page = "```md\n{* ../../docs_src/first/app.py *}\n```\n";

    assert_eq!(expand(page, "docs/en/first.md", repo), page);
}

#[test]
fn a_page_cannot_grow_without_bound() {
    let page = "{* docs_src/first/app.py *}\n".repeat(100_000);

    assert!(expand(&page, "README.md", repo).len() < 400 * 1024);
}

#[test]
fn targets_are_the_files_a_checkout_must_hold() {
    let page = "{* ../../docs_src/first/app.py hl[3] *}\n--8<-- \"docs_src/notes.txt:part\"\n{* ../../../../../x *}\n";

    let wanted: Vec<String> = targets(page, "docs/en/first.md").into_iter().collect();

    assert_eq!(
        wanted,
        [
            "docs/en/docs_src/notes.txt",
            "docs_src/first/app.py",
            "docs_src/notes.txt"
        ]
    );
}
